use anyhow::Result;
use blake3::Hasher;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use log::{debug, warn};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use crate::document::{Document, DocumentContent};
use crate::error::BuildError;

/// What a configuration change ([`BuildCache::commit_configuration`]) and a fresh
/// environment ([`BuildCache::clear`]) leave of the cache directory:
/// intersphinx's inventory cache ([`crate::intersphinx::CACHE_DIR_NAME`]).
/// Sphinx keeps it in its doctree directory (`app.doctreedir /
/// '__intersphinx_cache__'`, `SP/sphinx/ext/intersphinx/_load.py:186-190`),
/// which neither a configuration change nor a fresh environment deletes,
/// and reads a project's file there whenever its own memory holds no
/// inventory for the project's target URI and the file is not older than
/// `intersphinx_cache_limit` (`_load.py:264-280`).
const KEPT_ACROSS_CLEARS: [&str; 1] = [crate::intersphinx::CACHE_DIR_NAME];

/// Whether `name` is an entry the cache writes in its directory, which it
/// may delete: the doctrees (`doctrees/`, `SphinxBuilder::doctree_path`),
/// the environment (`env.bin`, [`crate::env::ENV_FILENAME`]), the
/// configuration's claim (`.config-fingerprint`) and a document's entry
/// (`<blake3 hex>.json`, [`BuildCache::get_cache_file_path`]). With `-d` the
/// directory is the user's, where Sphinx only ever adds files: every
/// other entry stays.
fn is_cache_entry(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    if matches!(
        name,
        "doctrees" | crate::env::ENV_FILENAME | ".config-fingerprint"
    ) {
        return true;
    }
    name.strip_suffix(".json").is_some_and(|hash| {
        hash.len() == 64
            && hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

/// Empty `dir` of the entries the cache writes ([`is_cache_entry`]), all
/// but [`KEPT_ACROSS_CLEARS`], creating it when it is missing.
fn empty_keeping_inventories(dir: &Path) -> Result<()> {
    if dir.is_dir() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if KEPT_ACROSS_CLEARS
                .iter()
                .any(|kept| entry.file_name() == *kept)
                || !is_cache_entry(&entry.file_name())
            {
                continue;
            }
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(entry.path())?;
            } else {
                std::fs::remove_file(entry.path())?;
            }
        }
    }
    std::fs::create_dir_all(dir)?;
    Ok(())
}

pub struct BuildCache {
    cache_dir: PathBuf,
    config_fingerprint: String,
    config_changed: bool,
    documents: Arc<DashMap<PathBuf, CachedDocument>>,
    file_hashes: Arc<RwLock<HashMap<PathBuf, String>>>,
    hit_count: Arc<RwLock<usize>>,
    miss_count: Arc<RwLock<usize>>,
    /// How many documents [`Self::store_document`] has stored, each one
    /// written to its cache file.
    store_count: Arc<RwLock<usize>>,
    max_size_mb: usize,
    expiration_duration: Duration,
    /// Whether a configuration change ([`Self::new`]) left the directory
    /// to be emptied and claimed once the build gets past Sphinx's
    /// application set-up ([`Self::commit_configuration`]).
    wipe_pending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedDocument {
    document: Document,
    hash: String,
    cached_at: DateTime<Utc>,
    access_count: usize,
    size_bytes: usize,
}

impl BuildCache {
    pub fn new(
        cache_dir: PathBuf,
        max_size_mb: usize,
        expiration_hours: u64,
        config_fingerprint: &str,
    ) -> Result<Self> {
        std::fs::create_dir_all(&cache_dir)?;

        // Cached documents were produced under a specific configuration; if
        // the configuration changed, everything in the cache is stale, but
        // the inventories intersphinx fetched ([`KEPT_ACROSS_CLEARS`]). The
        // stale files are not loaded, and stay on disk, with the old claim,
        // until the build gets past Sphinx's application set-up
        // ([`Self::commit_configuration`]): a build that fails before
        // leaves them, as Sphinx leaves its pickle and doctrees.
        let fingerprint_file = cache_dir.join(".config-fingerprint");
        let stored = std::fs::read_to_string(&fingerprint_file).unwrap_or_default();
        let config_changed = stored.trim() != config_fingerprint;
        if config_changed && !stored.is_empty() {
            debug!("Configuration changed; discarding cache");
        }

        let cache = Self {
            cache_dir,
            config_fingerprint: config_fingerprint.to_string(),
            config_changed,
            documents: Arc::new(DashMap::new()),
            file_hashes: Arc::new(RwLock::new(HashMap::new())),
            hit_count: Arc::new(RwLock::new(0)),
            miss_count: Arc::new(RwLock::new(0)),
            store_count: Arc::new(RwLock::new(0)),
            max_size_mb,
            expiration_duration: Duration::from_secs(expiration_hours * 60 * 60),
            wipe_pending: config_changed,
        };

        // Load existing cache from disk
        if !config_changed {
            cache.load_from_disk()?;
        }

        Ok(cache)
    }

    /// The cache directory this cache was constructed with. Callers that
    /// persist their own files alongside the document cache -- e.g.
    /// `BuildEnvironment::save`'s `env.bin` -- ride the same directory and
    /// are therefore covered by the same fingerprint-mismatch wipe, all but
    /// intersphinx's inventory cache ([`KEPT_ACROSS_CLEARS`]). A changed
    /// fingerprint does not empty it at construction: the build empties it
    /// once past Sphinx's application set-up
    /// ([`Self::commit_configuration`]).
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Whether this cache directory's stored fingerprint disagreed with the
    /// configuration it was opened with — none of its documents were
    /// loaded, and the directory is emptied, documents, doctrees and
    /// `env.bin` included, of all but the inventories intersphinx fetched
    /// ([`KEPT_ACROSS_CLEARS`]), once the build gets past Sphinx's
    /// application set-up ([`Self::commit_configuration`]).
    ///
    /// A first build counts too (there is no stored fingerprint to agree
    /// with), and in that case the effect matches Sphinx's `CONFIG_NEW`:
    /// nothing carried over from a previous build is usable, so every
    /// document is outdated.
    ///
    /// The resemblance stops there, and deliberately so. Sphinx's
    /// `CONFIG_CHANGED` (`environment/__init__.py:366-369`) fires only for
    /// config values whose rebuild class is `'env'` and never deletes
    /// doctrees, the environment or the intersphinx cache; this crate
    /// compares one whole-configuration digest and empties the directory
    /// of all but the intersphinx cache. The digest is therefore taken over
    /// a *filtered* configuration — see `builder::EXCLUDED_FROM_FINGERPRINT`
    /// — so that operational flags (`-W`, `-n`), which Sphinx cannot
    /// invalidate on, cannot invalidate here either.
    pub fn config_changed(&self) -> bool {
        self.config_changed
    }

    /// Claim the directory for the configuration whose fingerprint is
    /// `config_fingerprint`, from now on: one the build changed as it ran
    /// (Sphinx's `check_master_doc`), which the environment it saves
    /// belongs to. The next build, opened with the configuration as written,
    /// then finds it changed and reads every document again, as Sphinx does
    /// when the configuration it pickled differs from `conf.py`'s.
    pub fn restamp(&mut self, config_fingerprint: &str) -> Result<()> {
        std::fs::write(
            self.cache_dir.join(".config-fingerprint"),
            config_fingerprint,
        )?;
        self.config_fingerprint = config_fingerprint.to_string();
        Ok(())
    }

    pub fn get_document(&self, file_path: &Path) -> Result<Document> {
        self.get_document_with(file_path, |_| Some(()))
            .map(|(document, ())| document)
            .ok_or_else(|| BuildError::Cache("Document not found in cache".to_string()).into())
    }

    /// Look up a cached document, letting the caller have the final say.
    ///
    /// `accept` runs only after the entry passed the cache's own checks
    /// (content+mtime hash, expiry). Returning `None` from it means the
    /// caller cannot actually use the entry — because some companion state
    /// it needs is missing, say — and the lookup is then counted and
    /// reported as a **miss**, not a hit: a "hit" the build has to redo
    /// anyway is not a hit. Anything `accept` computes from the document
    /// (loading that companion state) comes back alongside it, so callers
    /// don't have to do the work twice.
    pub fn get_document_with<T>(
        &self,
        file_path: &Path,
        accept: impl FnOnce(&Document) -> Option<T>,
    ) -> Option<(Document, T)> {
        let hash = match self.calculate_file_hash(file_path) {
            Ok(hash) => hash,
            Err(_) => {
                *self.miss_count.write() += 1;
                return None;
            }
        };

        // Clone what we need out of the `get` guard before touching the map
        // again: holding a DashMap `Ref` while calling `alter` on the same
        // key deadlocks on the shard lock.
        let cached = self
            .documents
            .get(file_path)
            .map(|c| (c.hash.clone(), c.cached_at, c.document.clone()));

        if let Some((cached_hash, cached_at, document)) = cached {
            if cached_hash == hash && !self.is_expired(&cached_at) {
                if let Some(extra) = accept(&document) {
                    // Update access count
                    self.documents.alter(file_path, |_, mut cached| {
                        cached.access_count += 1;
                        cached
                    });

                    *self.hit_count.write() += 1;
                    debug!("Cache hit for {}", file_path.display());
                    return Some((document, extra));
                }
            } else {
                // Remove expired or outdated entry. A caller-rejected entry
                // is left alone: it is still a valid record of the file,
                // and the rebuild that follows overwrites it anyway.
                self.documents.remove(file_path);
            }
        }

        *self.miss_count.write() += 1;
        debug!("Cache miss for {}", file_path.display());
        None
    }

    pub fn store_document(&self, file_path: &Path, document: &Document) -> Result<()> {
        let hash = self.calculate_file_hash(file_path)?;
        let size_bytes = self.estimate_document_size(document);

        let cached_doc = CachedDocument {
            document: document.clone(),
            hash: hash.clone(),
            cached_at: Utc::now(),
            access_count: 1,
            size_bytes,
        };

        // Check if we need to evict some entries
        self.evict_if_needed(size_bytes)?;

        self.documents.insert(file_path.to_path_buf(), cached_doc);
        self.file_hashes
            .write()
            .insert(file_path.to_path_buf(), hash.clone());

        debug!(
            "Cached document: {} ({} bytes)",
            file_path.display(),
            size_bytes
        );

        // Persist to disk asynchronously
        self.persist_to_disk(file_path, document)?;
        *self.store_count.write() += 1;

        Ok(())
    }

    #[allow(dead_code)]
    pub fn invalidate(&self, file_path: &Path) {
        self.documents.remove(file_path);
        self.file_hashes.write().remove(file_path);

        // Remove from disk cache
        let cache_file = self.get_cache_file_path(file_path);
        if cache_file.exists() {
            if let Err(e) = std::fs::remove_file(&cache_file) {
                warn!(
                    "Failed to remove cache file {}: {}",
                    cache_file.display(),
                    e
                );
            }
        }

        debug!("Invalidated cache for {}", file_path.display());
    }

    /// Empty the cache, in memory and on disk (`-E`, `--clean`), of all but
    /// the inventories intersphinx fetched ([`KEPT_ACROSS_CLEARS`]), which
    /// Sphinx's fresh environment reads from its doctree directory too.
    ///
    /// The fingerprint file is written back immediately: it records which
    /// configuration the *directory* belongs to, and leaving it missing
    /// would make the next build mistake this deliberate emptying for a
    /// configuration change and throw away everything the build that
    /// follows this one is about to cache.
    #[allow(dead_code)]
    pub fn clear(&self) -> Result<()> {
        self.documents.clear();
        self.file_hashes.write().clear();
        *self.hit_count.write() = 0;
        *self.miss_count.write() = 0;
        *self.store_count.write() = 0;

        empty_keeping_inventories(&self.cache_dir)?;
        std::fs::write(
            self.cache_dir.join(".config-fingerprint"),
            &self.config_fingerprint,
        )?;

        debug!("Cleared all cache");
        Ok(())
    }

    /// Empty the directory a configuration change made stale ([`Self::new`])
    /// of all but the inventories intersphinx fetched
    /// ([`KEPT_ACROSS_CLEARS`]), and claim it for this configuration, once
    /// the build gets past Sphinx's application set-up. A build that fails
    /// before (a fresh environment's discovery crash, the HTML builder's
    /// `init()`, intersphinx at `builder-inited`) never calls it: Sphinx's
    /// pickle and doctrees are untouched then, so its next build loads
    /// them, and finds the configuration changed again or, with the
    /// configuration put back, nothing to re-read.
    pub fn commit_configuration(&mut self) -> Result<()> {
        if std::mem::take(&mut self.wipe_pending) {
            empty_keeping_inventories(&self.cache_dir)?;
            std::fs::write(
                self.cache_dir.join(".config-fingerprint"),
                &self.config_fingerprint,
            )?;
        }
        Ok(())
    }

    /// Remove the environment a build saved here (`env.bin`), after a
    /// build that failed: Sphinx unlinks its `environment.pickle` on any
    /// exception in `build()` (`SP/sphinx/application.py:445-451`), so the
    /// next build starts from a fresh environment and reads every document
    /// again. The documents and doctrees stay, as Sphinx's doctrees do;
    /// a fresh environment does not trust them.
    pub fn discard_environment(&self) {
        let env_file = self.cache_dir.join(crate::env::ENV_FILENAME);
        if env_file.is_file() {
            if let Err(e) = std::fs::remove_file(&env_file) {
                warn!(
                    "Failed to remove the environment {}: {}",
                    env_file.display(),
                    e
                );
            }
        }
    }

    pub fn hit_count(&self) -> usize {
        *self.hit_count.read()
    }

    #[allow(dead_code)]
    pub fn miss_count(&self) -> usize {
        *self.miss_count.read()
    }

    /// How many documents this cache has stored, and written to disk,
    /// since it was opened or last cleared.
    pub fn store_count(&self) -> usize {
        *self.store_count.read()
    }

    #[allow(dead_code)]
    pub fn hit_ratio(&self) -> f64 {
        let hits = *self.hit_count.read() as f64;
        let misses = *self.miss_count.read() as f64;
        if hits + misses > 0.0 {
            hits / (hits + misses)
        } else {
            0.0
        }
    }

    pub fn size_mb(&self) -> f64 {
        let total_bytes: usize = self
            .documents
            .iter()
            .map(|entry| entry.value().size_bytes)
            .sum();
        total_bytes as f64 / 1024.0 / 1024.0
    }

    fn calculate_file_hash(&self, file_path: &Path) -> Result<String> {
        let content = std::fs::read(file_path)?;
        let metadata = std::fs::metadata(file_path)?;

        let mut hasher = Hasher::new();
        hasher.update(&content);

        // Include file metadata in hash
        if let Ok(modified) = metadata.modified() {
            if let Ok(duration) = modified.duration_since(UNIX_EPOCH) {
                hasher.update(&duration.as_secs().to_le_bytes());
            }
        }

        Ok(hasher.finalize().to_hex().to_string())
    }

    fn is_expired(&self, cached_at: &DateTime<Utc>) -> bool {
        let now = Utc::now();
        let elapsed = now.signed_duration_since(*cached_at);
        elapsed.num_seconds() > self.expiration_duration.as_secs() as i64
    }

    fn estimate_document_size(&self, document: &Document) -> usize {
        // Rough estimate of document size in memory
        source_len(&document.content)
            + document.title.len()
            + document.source_path.to_string_lossy().len()
            + document.output_path.to_string_lossy().len()
            + 1024 // Overhead for other fields
    }

    fn evict_if_needed(&self, new_size: usize) -> Result<()> {
        let current_size_mb = self.size_mb();
        let new_size_mb = (new_size as f64) / 1024.0 / 1024.0;

        if current_size_mb + new_size_mb > self.max_size_mb as f64 {
            self.evict_least_accessed_entries(new_size_mb)?;
        }

        Ok(())
    }

    /// Evict entries with the lowest access counts (LFU-style). This is not
    /// LRU — recency is not tracked — and is named accordingly.
    fn evict_least_accessed_entries(&self, space_needed_mb: f64) -> Result<()> {
        let mut entries: Vec<_> = self
            .documents
            .iter()
            .map(|entry| {
                (
                    entry.key().clone(),
                    entry.value().access_count,
                    entry.value().size_bytes,
                )
            })
            .collect();

        // Sort by access count (least-accessed first)
        entries.sort_by_key(|(_, access_count, _)| *access_count);

        let mut space_freed_mb = 0.0;
        for (path, _, size_bytes) in entries {
            if space_freed_mb >= space_needed_mb {
                break;
            }

            self.documents.remove(&path);
            self.file_hashes.write().remove(&path);
            space_freed_mb += (size_bytes as f64) / 1024.0 / 1024.0;

            debug!(
                "Evicted {} from cache ({} MB)",
                path.display(),
                size_bytes as f64 / 1024.0 / 1024.0
            );
        }

        Ok(())
    }

    fn load_from_disk(&self) -> Result<()> {
        if !self.cache_dir.exists() {
            return Ok(());
        }

        for entry in std::fs::read_dir(&self.cache_dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry.path().extension().is_some_and(|ext| ext == "json")
            {
                if let Err(e) = self.load_cache_file(&entry.path()) {
                    warn!(
                        "Failed to load cache file {}: {}",
                        entry.path().display(),
                        e
                    );
                }
            }
        }

        debug!("Loaded {} documents from disk cache", self.documents.len());
        Ok(())
    }

    fn load_cache_file(&self, cache_file: &Path) -> Result<()> {
        let content = std::fs::read_to_string(cache_file)?;
        let cached_doc: CachedDocument = serde_json::from_str(&content)?;

        // Check if the cached document is still valid
        if !self.is_expired(&cached_doc.cached_at) {
            let source_path = &cached_doc.document.source_path;
            if source_path.exists() {
                let current_hash = self.calculate_file_hash(source_path)?;
                if current_hash == cached_doc.hash {
                    self.documents.insert(source_path.clone(), cached_doc);
                }
            }
        }

        Ok(())
    }

    fn persist_to_disk(&self, file_path: &Path, _document: &Document) -> Result<()> {
        let cache_file = self.get_cache_file_path(file_path);
        if let Some(parent) = cache_file.parent() {
            std::fs::create_dir_all(parent)?;
        }

        if let Some(cached_doc) = self.documents.get(file_path) {
            let content = serde_json::to_string_pretty(&*cached_doc)?;
            std::fs::write(&cache_file, content)?;
        }

        Ok(())
    }

    fn get_cache_file_path(&self, file_path: &Path) -> PathBuf {
        let hash = blake3::hash(file_path.to_string_lossy().as_bytes());
        let filename = format!("{}.json", hash.to_hex());
        self.cache_dir.join(filename)
    }
}

/// The length of a document's source text.
fn source_len(content: &DocumentContent) -> usize {
    match content {
        DocumentContent::RestructuredText(rst) => rst.raw.len(),
        DocumentContent::Markdown(md) => md.raw.len(),
        DocumentContent::PlainText(text) => text.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn make_document(source: &Path) -> Document {
        let mut doc = Document::new(source.to_path_buf(), source.with_extension("html"));
        doc.title = "cached".to_string();
        doc.source_mtime = Utc::now();
        doc
    }

    #[test]
    fn roundtrip_preserves_the_document() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();

        let cache = BuildCache::new(tmp.path().join("cache"), 500, 24, "fp-1").unwrap();
        cache
            .store_document(&source, &make_document(&source))
            .unwrap();

        let restored = cache.get_document(&source).unwrap();
        assert_eq!(restored.title, "cached");
        assert_eq!(restored.source_path, source);
        assert_eq!(cache.hit_count(), 1);
    }

    /// An entry of 0.8.0 holds the page it was written with, which
    /// decoding ignores: neither [`CachedDocument`] nor [`Document`] may
    /// deny unknown fields.
    #[test]
    fn an_entry_with_an_html_key_still_decodes() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();
        let cache_dir = tmp.path().join("cache");

        let mut cache = BuildCache::new(cache_dir.clone(), 500, 24, "fp-1").unwrap();
        cache.commit_configuration().unwrap();
        cache
            .store_document(&source, &make_document(&source))
            .unwrap();
        let entry = cache.get_cache_file_path(&source);
        let text = std::fs::read_to_string(&entry).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["document"]["html"] = "<html><body>old</body></html>".into();
        std::fs::write(&entry, value.to_string()).unwrap();

        let cache = BuildCache::new(cache_dir, 500, 24, "fp-1").unwrap();
        assert_eq!(cache.get_document(&source).unwrap().title, "cached");
        assert_eq!(cache.hit_count(), 1);
    }

    #[test]
    fn the_size_estimate_counts_the_source() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();

        let size_with = |name: &str, bytes: usize| {
            let cache = BuildCache::new(tmp.path().join(name), 500, 24, "fp-1").unwrap();
            let mut document = make_document(&source);
            document.content = DocumentContent::PlainText("x".repeat(bytes));
            cache.store_document(&source, &document).unwrap();
            cache.size_mb()
        };
        let difference = size_with("full", 1000) - size_with("empty", 0);
        assert!((difference - 1000.0 / 1024.0 / 1024.0).abs() < 1e-12);
    }

    #[test]
    fn warm_hit_does_not_deadlock() {
        // Regression: `get` guard held across `alter` on the same DashMap key
        // deadlocked every warm incremental rebuild.
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();

        let cache = BuildCache::new(tmp.path().join("cache"), 500, 24, "fp-1").unwrap();
        cache
            .store_document(&source, &make_document(&source))
            .unwrap();
        for _ in 0..3 {
            cache.get_document(&source).unwrap();
        }
        assert_eq!(cache.hit_count(), 3);
    }

    #[test]
    fn caller_rejected_entry_counts_as_a_miss() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();

        let cache = BuildCache::new(tmp.path().join("cache"), 500, 24, "fp-1").unwrap();
        cache
            .store_document(&source, &make_document(&source))
            .unwrap();

        let rejected = cache.get_document_with(&source, |_| None::<()>);
        assert!(rejected.is_none());
        assert_eq!(cache.hit_count(), 0, "a rejected entry is not a hit");
        assert_eq!(cache.miss_count(), 1);

        // The entry survives rejection, so a later accepting lookup hits.
        let accepted = cache.get_document_with(&source, |doc| Some(doc.title.clone()));
        assert_eq!(accepted.map(|(_, title)| title).as_deref(), Some("cached"));
        assert_eq!(cache.hit_count(), 1);
    }

    #[test]
    fn changed_fingerprint_discards_persisted_cache() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();
        let cache_dir = tmp.path().join("cache");

        {
            let mut cache = BuildCache::new(cache_dir.clone(), 500, 24, "fp-1").unwrap();
            cache.commit_configuration().unwrap();
            cache
                .store_document(&source, &make_document(&source))
                .unwrap();
        }

        // Same fingerprint: persisted entry survives.
        {
            let cache = BuildCache::new(cache_dir.clone(), 500, 24, "fp-1").unwrap();
            assert!(cache.get_document(&source).is_ok());
        }

        // Different fingerprint: cache is wiped.
        {
            let cache = BuildCache::new(cache_dir, 500, 24, "fp-2").unwrap();
            assert!(cache.get_document(&source).is_err());
        }
    }

    #[test]
    fn clearing_keeps_the_directory_claimed_by_this_configuration() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();
        let cache_dir = tmp.path().join("cache");

        {
            let cache = BuildCache::new(cache_dir.clone(), 500, 24, "fp-1").unwrap();
            cache.clear().unwrap();
            // What a build after `-E`/`--clean` caches:
            cache
                .store_document(&source, &make_document(&source))
                .unwrap();
        }

        let cache = BuildCache::new(cache_dir, 500, 24, "fp-1").unwrap();
        assert!(
            !cache.config_changed(),
            "an emptied cache still belongs to the configuration that emptied it"
        );
        assert!(
            cache.get_document(&source).is_ok(),
            "a cleared cache that was refilled must survive to the next build"
        );
    }

    #[test]
    fn config_changed_reports_the_wipe() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path().join("cache");

        // A first build has nothing to agree with: everything is new. It
        // claims the directory once past the set-up.
        let mut cache = BuildCache::new(cache_dir.clone(), 500, 24, "fp-1").unwrap();
        assert!(cache.config_changed());
        cache.commit_configuration().unwrap();
        assert!(!BuildCache::new(cache_dir.clone(), 500, 24, "fp-1")
            .unwrap()
            .config_changed());
        assert!(BuildCache::new(cache_dir, 500, 24, "fp-2")
            .unwrap()
            .config_changed());
    }

    #[test]
    fn a_restamped_directory_belongs_to_the_configuration_the_build_changed_to() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();
        let cache_dir = tmp.path().join("cache");

        {
            let mut cache = BuildCache::new(cache_dir.clone(), 500, 24, "as-written").unwrap();
            cache.restamp("as-changed").unwrap();
            cache
                .store_document(&source, &make_document(&source))
                .unwrap();
        }
        // The next build, opened with the configuration as written, starts
        // over.
        let mut cache = BuildCache::new(cache_dir.clone(), 500, 24, "as-written").unwrap();
        assert!(cache.config_changed());
        assert!(cache.get_document(&source).is_err());

        // A clear after a restamp keeps the changed configuration's claim.
        cache.restamp("as-changed").unwrap();
        cache.clear().unwrap();
        assert!(!BuildCache::new(cache_dir, 500, 24, "as-changed")
            .unwrap()
            .config_changed());
    }

    /// The entries the cache writes, and nothing else, are its to delete.
    #[test]
    fn only_the_cache_s_own_entries_are_deleted() {
        let hash = "0123456789abcdef".repeat(4);
        for name in [
            "doctrees",
            "env.bin",
            ".config-fingerprint",
            format!("{hash}.json").as_str(),
        ] {
            assert!(is_cache_entry(std::ffi::OsStr::new(name)), "{name}");
        }
        for name in [
            "notes.txt",
            "keepme",
            crate::intersphinx::CACHE_DIR_NAME,
            "environment.pickle",
            format!("{}.json", hash.to_uppercase()).as_str(),
            format!("{}.json", &hash[1..]).as_str(),
            "x.json",
        ] {
            assert!(!is_cache_entry(std::ffi::OsStr::new(name)), "{name}");
        }
    }

    /// Sphinx keeps the inventories intersphinx fetched in its doctree
    /// directory, which neither a configuration change nor a fresh
    /// environment deletes: a configuration change and a clear (`-E`)
    /// empty the cache directory of the entries the cache wrote, documents
    /// and doctrees, and keep `__intersphinx_cache__` with its files and
    /// their mtimes, which the next build reads before it would fetch.
    #[test]
    fn the_inventory_cache_survives_a_configuration_change_and_a_fresh_environment() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();
        let cache_dir = tmp.path().join("cache");
        let inventories = cache_dir.join(crate::intersphinx::CACHE_DIR_NAME);
        let inventory = inventories.join("x_objects.inv");
        let doctree = cache_dir.join("doctrees").join("page.doctree");

        let fill = || {
            std::fs::create_dir_all(&inventories).unwrap();
            std::fs::write(&inventory, b"# Sphinx inventory version 2\n").unwrap();
            std::fs::create_dir_all(doctree.parent().unwrap()).unwrap();
            std::fs::write(&doctree, b"doctree").unwrap();
        };
        let mtime = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();

        let cache = BuildCache::new(cache_dir.clone(), 500, 24, "before").unwrap();
        fill();
        cache
            .store_document(&source, &make_document(&source))
            .unwrap();
        let fetched_at = mtime(&inventory);
        drop(cache);

        let mut cache = BuildCache::new(cache_dir.clone(), 500, 24, "after").unwrap();
        assert!(cache.config_changed());
        cache.commit_configuration().unwrap();
        assert!(cache.get_document(&source).is_err(), "documents go");
        assert!(!doctree.exists(), "doctrees go");
        assert_eq!(
            std::fs::read(&inventory).unwrap(),
            b"# Sphinx inventory version 2\n"
        );
        assert_eq!(mtime(&inventory), fetched_at, "the expiry basis stays");

        fill();
        cache
            .store_document(&source, &make_document(&source))
            .unwrap();
        cache.clear().unwrap();
        assert!(cache.get_document(&source).is_err());
        assert!(!doctree.exists());
        assert!(inventory.is_file(), "a fresh environment keeps it too");
        assert!(!BuildCache::new(cache_dir, 500, 24, "after")
            .unwrap()
            .config_changed());
    }

    /// A configuration change empties the directory only once the build
    /// gets past Sphinx's application set-up: a build that fails before
    /// leaves the documents, the doctrees, the environment and the claim
    /// where they were, so the next build with the old configuration finds
    /// every document current. A failed build's environment goes.
    #[test]
    fn a_configuration_change_empties_the_directory_past_the_set_up() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();
        let cache_dir = tmp.path().join("cache");
        let env_file = cache_dir.join(crate::env::ENV_FILENAME);
        let doctree = cache_dir.join("doctrees").join("page.doctree");
        {
            let mut cache = BuildCache::new(cache_dir.clone(), 500, 24, "before").unwrap();
            cache.commit_configuration().unwrap();
            cache
                .store_document(&source, &make_document(&source))
                .unwrap();
            std::fs::write(&env_file, b"saved").unwrap();
            std::fs::create_dir_all(doctree.parent().unwrap()).unwrap();
            std::fs::write(&doctree, b"doctree").unwrap();
        }

        // A build that fails while it sets up.
        {
            let cache = BuildCache::new(cache_dir.clone(), 500, 24, "after").unwrap();
            assert!(cache.config_changed());
            assert!(
                cache.get_document(&source).is_err(),
                "a stale document is not loaded"
            );
        }
        assert_eq!(std::fs::read(&env_file).unwrap(), b"saved");
        assert!(doctree.is_file());
        let cache = BuildCache::new(cache_dir.clone(), 500, 24, "before").unwrap();
        assert!(!cache.config_changed(), "the claim is the old one still");
        assert!(cache.get_document(&source).is_ok(), "the documents stay");
        drop(cache);

        // A build that gets past it.
        let mut cache = BuildCache::new(cache_dir.clone(), 500, 24, "after").unwrap();
        cache.commit_configuration().unwrap();
        assert!(!env_file.exists());
        assert!(!doctree.exists());
        assert!(!BuildCache::new(cache_dir.clone(), 500, 24, "after")
            .unwrap()
            .config_changed());

        std::fs::write(&env_file, b"saved").unwrap();
        cache.discard_environment();
        assert!(!env_file.exists());
    }

    #[test]
    fn expiration_hours_are_plumbed() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("page.rst");
        std::fs::write(&source, "Page\n----\n").unwrap();

        // 0-hour expiry: everything is expired immediately.
        let cache = BuildCache::new(tmp.path().join("cache"), 500, 0, "fp-1").unwrap();
        cache
            .store_document(&source, &make_document(&source))
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert!(
            cache.get_document(&source).is_err(),
            "entries must expire per the configured horizon"
        );
    }
}
