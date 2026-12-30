use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use flate2::read::ZlibDecoder;

use super::text_diff::first_differing_line;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    SearchIndex,
    NeedsJson,
    /// sphinx-needs' `schema_violations.json`: text, with the wall-clock
    /// validation figures zeroed on both sides (the oracle runner zeroes
    /// them in the reference).
    NeedsSchemaReport,
    ObjectsInventory,
    TextCrlf,
    ExactBytes,
}

#[derive(Debug, Clone, Copy)]
pub struct WarningRoots<'a> {
    pub source_root: Option<&'a Path>,
    pub output_root: Option<&'a Path>,
    pub doctree_root: Option<&'a Path>,
    pub case_root: Option<&'a Path>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub category: String,
    pub logical_path: String,
    pub first_expected_line: Option<usize>,
    pub expected: String,
    pub actual: String,
    pub detail: String,
}

/// What the exhaustive run makes of a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum CaseOutcome {
    /// Nothing differs, and no row of a gap table names the case.
    Passed,
    /// The case differs as these rows of the gap tables say, and in nothing
    /// else.
    Allowed(Vec<String>),
    /// The case differs and no row names it, or a row names it and these
    /// checks fail.
    Failed(Vec<String>),
}

impl CaseOutcome {
    fn name(&self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Allowed(_) => "allowed",
            Self::Failed(_) => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseResult {
    pub profile: String,
    pub source_set: String,
    pub case_id: String,
    pub html_status: String,
    pub exception_type: Option<String>,
    pub needs_status: Option<String>,
    pub outcome: CaseOutcome,
    pub run_dir: String,
    pub rerun_filter: String,
    pub common_mismatch_count: usize,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct InventoryRecord {
    pub name: String,
    pub domain_role: String,
    pub priority: i32,
    pub uri: String,
    pub display_name: String,
    /// `None` for a parsed record: a payload line Sphinx's loader reads a
    /// record from (with a priority that fits an `i32`) whose canonical
    /// re-join, `{name} {domain_role} {priority} {uri} {display_name}`, equals
    /// the line. `Some(line)`, verbatim, for every other line, a raw record
    /// compared byte for byte; its other fields are then empty and its
    /// priority 0. Each line is read on its own: the loader's skip of a
    /// `py:module` line whose module an earlier line already recorded
    /// (`SP/sphinx/util/inventory.py:129-134`) is not modelled, so that line
    /// is parsed too.
    pub raw: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct IndexDocument {
    pub schema_version: u32,
    pub generator: String,
    pub profiles: BTreeMap<String, ProfileRecord>,
    pub cases: Vec<CaseRecord>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ProfileRecord {
    pub sphinx: String,
    pub docutils: String,
    pub platform: String,
    pub needs_version: Option<String>,
    pub needs_commit: Option<String>,
    pub needs_tree: Option<String>,
    pub lock_path: String,
    pub lock_sha256: String,
    pub determinism_shims: Vec<String>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct OriginRecord {
    pub source_set: String,
    pub origin_path: String,
    pub pytest_node_ids: Vec<String>,
    pub variants_not_captured: bool,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FileStorage {
    Input,
    Ref,
    Blob,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct FileRecord {
    pub logical_path: String,
    pub storage: FileStorage,
    pub storage_path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CaseStatus {
    Built,
    BuildError,
    ReferenceCrash,
    ExcludedNetwork,
    ExcludedPlantuml,
}

impl CaseStatus {
    pub fn is_excluded(self) -> bool {
        matches!(self, Self::ExcludedNetwork | Self::ExcludedPlantuml)
    }

    pub fn is_runnable(self) -> bool {
        matches!(self, Self::Built | Self::BuildError)
    }

    /// Whether `html_oracle_aux_gate` builds a case of this status: every
    /// runnable case, and since 5b-T2a the reference-crash cases, whose exit
    /// status and warning stream are held to the crash rule and whose output
    /// tree is never compared. `is_runnable` alone defines R.
    pub fn runs_in_aux_gate(self) -> bool {
        self.is_runnable() || self == Self::ReferenceCrash
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct CaseRecord {
    pub profile: String,
    pub source_set: String,
    pub case_id: String,
    pub status: CaseStatus,
    pub exception_type: Option<String>,
    pub exit_code: Option<i32>,
    pub warnings: String,
    pub excluded_reason: Option<String>,
    pub origin: OriginRecord,
    pub input_files: Vec<FileRecord>,
    pub input_sha256: String,
    pub tree_sha256: String,
    pub files: Vec<FileRecord>,
    pub needs_json: Option<FileRecord>,
    pub needs_status: Option<CaseStatus>,
    pub needs_exit_code: Option<i32>,
    pub needs_warnings: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReferenceCase {
    pub profile: String,
    pub source_set: String,
    pub case_id: String,
    pub status: String,
    pub exception_type: Option<String>,
}

impl IndexDocument {
    pub fn from_value(value: Value) -> Result<Self, String> {
        let document: Self = serde_json::from_value(value).map_err(|error| error.to_string())?;
        document.validate_shape()?;
        Ok(document)
    }

    pub fn load(index_path: &Path) -> Result<Self, String> {
        let bytes = fs::read(index_path)
            .map_err(|error| format!("read {}: {error}", index_path.display()))?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("parse {}: {error}", index_path.display()))?;
        let document = Self::from_value(value)?;
        let profile_root = index_path
            .parent()
            .ok_or_else(|| format!("index has no parent: {}", index_path.display()))?;
        document.validate_files(profile_root)?;
        Ok(document)
    }

    pub fn validate_shape(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err(format!(
                "unsupported schema_version {}",
                self.schema_version
            ));
        }
        if self.generator != "html-oracle/1" {
            return Err(format!("unexpected generator {:?}", self.generator));
        }
        for profile_name in self.profiles.keys() {
            if !matches!(profile_name.as_str(), "core" | "local_needs") {
                return Err(format!("unknown profile {profile_name:?}"));
            }
        }
        for (profile_name, profile) in &self.profiles {
            validate_sha256(
                &profile.lock_sha256,
                &format!("profile {profile_name} lock_sha256"),
            )?;
            validate_relative_path(&profile.lock_path, "lock_path")?;
            if profile.sphinx.is_empty() || profile.docutils.is_empty() {
                return Err(format!(
                    "profile {profile_name} lacks a sphinx or docutils version"
                ));
            }
            if profile.determinism_shims.is_empty() {
                return Err(format!(
                    "profile {profile_name} records no determinism shims"
                ));
            }
            let needs_pins = [
                &profile.needs_version,
                &profile.needs_commit,
                &profile.needs_tree,
            ];
            let pinned = needs_pins.iter().filter(|pin| pin.is_some()).count();
            let expected = if profile_name_is_local_needs(profile_name) {
                needs_pins.len()
            } else {
                0
            };
            if pinned != expected {
                return Err(format!(
                    "profile {profile_name} must record {expected} sphinx-needs pins, found {pinned}"
                ));
            }
        }

        let mut previous_key: Option<(&str, &str, &str)> = None;
        let mut keys = BTreeSet::new();
        for case in &self.cases {
            let key = (
                case.profile.as_str(),
                case.source_set.as_str(),
                case.case_id.as_str(),
            );
            if !keys.insert(key) {
                return Err(format!("duplicate case key {}/{}/{}", key.0, key.1, key.2));
            }
            if let Some(previous) = previous_key {
                if key < previous {
                    return Err(format!(
                        "cases are not sorted: {}/{}/{} follows {}/{}/{}",
                        key.0, key.1, key.2, previous.0, previous.1, previous.2
                    ));
                }
            }
            previous_key = Some(key);

            self.profiles
                .get(&case.profile)
                .ok_or_else(|| format!("case references unknown profile {:?}", case.profile))?;
            if case.origin.source_set != case.source_set {
                return Err(format!(
                    "origin source_set {:?} does not match case source_set {:?}",
                    case.origin.source_set, case.source_set
                ));
            }
            validate_case(case, profile_name_is_local_needs(&case.profile))?;
        }
        Ok(())
    }

    pub fn validate_files(&self, profile_root: &Path) -> Result<(), String> {
        let mut expected = BTreeSet::new();
        // One theme file is a record of every case: it is read and hashed once.
        let mut hashed = BTreeMap::new();
        for case in &self.cases {
            let input_entries = case
                .input_files
                .iter()
                .map(|record| {
                    self.validate_file_record(
                        profile_root,
                        record,
                        &[FileStorage::Input],
                        &mut hashed,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            let output_entries = case
                .files
                .iter()
                .map(|record| {
                    self.validate_file_record(
                        profile_root,
                        record,
                        &[FileStorage::Ref, FileStorage::Blob],
                        &mut hashed,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            if case.status.is_excluded() {
                continue;
            }
            let input_hash = canonical_hash(&input_entries);
            if input_hash != case.input_sha256 {
                return Err(format!(
                    "input_sha256 mismatch for {}/{}/{}: expected {}, got {}",
                    case.profile, case.source_set, case.case_id, case.input_sha256, input_hash
                ));
            }
            let tree_hash = canonical_hash(&output_entries);
            if tree_hash != case.tree_sha256 {
                return Err(format!(
                    "tree_sha256 mismatch for {}/{}/{}: expected {}, got {}",
                    case.profile, case.source_set, case.case_id, case.tree_sha256, tree_hash
                ));
            }
            for record in case.input_files.iter().chain(case.files.iter()) {
                expected.insert(record.storage_path.clone());
            }
            if let Some(record) = &case.needs_json {
                self.validate_file_record(profile_root, record, &[FileStorage::Ref], &mut hashed)?;
                expected.insert(record.storage_path.clone());
            }
        }
        validate_reverse_artifacts(profile_root, &expected)
    }

    /// Checks one record against its file and returns its logical path and
    /// hash. `hashed` holds the size and the hash of every file read so far,
    /// by storage path; each record is compared with them all the same.
    fn validate_file_record(
        &self,
        profile_root: &Path,
        record: &FileRecord,
        allowed_storages: &[FileStorage],
        hashed: &mut BTreeMap<String, (u64, String)>,
    ) -> Result<(String, String), String> {
        if !allowed_storages.contains(&record.storage) {
            return Err(format!(
                "storage kind {:?} is not allowed for {}: expected one of {:?}",
                record.storage, record.logical_path, allowed_storages
            ));
        }
        validate_relative_path(&record.logical_path, "logical_path")?;
        validate_relative_path(&record.storage_path, "storage_path")?;
        validate_sha256(&record.sha256, &format!("{} sha256", record.logical_path))?;
        let expected_prefix = match record.storage {
            FileStorage::Input => "inputs/",
            FileStorage::Ref => "refs/",
            FileStorage::Blob => "blobs/",
        };
        if !record.storage_path.starts_with(expected_prefix) {
            return Err(format!(
                "{} storage path must start with {expected_prefix:?}",
                record.logical_path
            ));
        }
        if !hashed.contains_key(&record.storage_path) {
            let path = profile_root.join(
                record
                    .storage_path
                    .replace('/', std::path::MAIN_SEPARATOR_STR),
            );
            reject_symlink_components(profile_root, &path)?;
            let metadata = fs::metadata(&path)
                .map_err(|error| format!("read metadata {}: {error}", path.display()))?;
            if !metadata.is_file() {
                return Err(format!("{} is not a regular file", path.display()));
            }
            let bytes =
                fs::read(&path).map_err(|error| format!("read {}: {error}", path.display()))?;
            let size = u64::try_from(bytes.len()).map_err(|error| error.to_string())?;
            hashed.insert(record.storage_path.clone(), (size, sha256_hex(&bytes)));
        }
        let (size, actual_hash) = &hashed[&record.storage_path];
        if *size != record.size {
            return Err(format!(
                "size mismatch for {}: ledger {}, file {size}",
                record.logical_path, record.size
            ));
        }
        if *actual_hash != record.sha256 {
            return Err(format!(
                "hash mismatch for {}: ledger {}, file {}",
                record.logical_path, record.sha256, actual_hash
            ));
        }
        Ok((record.logical_path.clone(), actual_hash.clone()))
    }
}

fn validate_case(case: &CaseRecord, local_needs: bool) -> Result<(), String> {
    validate_sha256(&case.input_sha256, "input_sha256")?;
    validate_sha256(&case.tree_sha256, "tree_sha256")?;
    validate_file_records_sorted(&case.input_files, "input_files")?;
    validate_file_records_sorted(&case.files, "files")?;
    if case.origin.origin_path.is_empty() {
        return Err(format!("empty origin_path for {}", case.case_id));
    }
    if case
        .origin
        .pytest_node_ids
        .windows(2)
        .any(|pair| pair[0] >= pair[1])
    {
        return Err(format!(
            "pytest_node_ids for {} are not sorted and unique",
            case.case_id
        ));
    }
    // The generator only detects uncaptured variants inside tests it
    // credited to the case, so the flag implies at least one node id.
    if case.origin.variants_not_captured && case.origin.pytest_node_ids.is_empty() {
        return Err(format!(
            "{} reports uncaptured variants without any pytest node id",
            case.case_id
        ));
    }
    validate_status_fields(case)?;

    if !local_needs
        && (case.needs_json.is_some()
            || case.needs_status.is_some()
            || case.needs_exit_code.is_some()
            || case.needs_warnings.is_some())
    {
        return Err(format!("core case {} has local-needs fields", case.case_id));
    }
    if local_needs
        && case.status.is_runnable()
        && (case.needs_status.is_none()
            || case.needs_exit_code.is_none()
            || case.needs_warnings.is_none())
    {
        return Err(format!(
            "runnable local-needs case {} has incomplete second-build fields",
            case.case_id
        ));
    }
    if let Some(needs_status) = case.needs_status {
        if !local_needs || !case.status.is_runnable() || needs_status.is_excluded() {
            return Err(format!(
                "needs status is not valid for case {}",
                case.case_id
            ));
        }
        match needs_status {
            CaseStatus::Built if case.needs_exit_code != Some(0) => {
                return Err(format!(
                    "built needs run for {} must have exit_code 0",
                    case.case_id
                ));
            }
            CaseStatus::BuildError
                if case.needs_exit_code.is_none() || case.needs_exit_code == Some(0) =>
            {
                return Err(format!(
                    "build-error needs run for {} must have a nonzero exit_code",
                    case.case_id
                ));
            }
            _ => {}
        }
    } else if case.needs_json.is_some()
        || case.needs_exit_code.is_some()
        || case.needs_warnings.is_some()
    {
        return Err(format!(
            "case {} has needs fields without needs_status",
            case.case_id
        ));
    }
    if let Some(record) = &case.needs_json {
        if record.storage != FileStorage::Ref {
            return Err(format!(
                "needs_json for {} must use ref storage",
                case.case_id
            ));
        }
        validate_relative_path(&record.logical_path, "needs_json.logical_path")?;
        validate_relative_path(&record.storage_path, "needs_json.storage_path")?;
        if !record.logical_path.ends_with("needs.json") {
            return Err(format!(
                "needs_json for {} has unexpected logical path",
                case.case_id
            ));
        }
    }
    if !local_needs && !case.input_files.is_empty() {
        // Core inputs are still valid; this branch documents that only the
        // four needs fields, not input materialization, are profile-specific.
    }
    Ok(())
}

fn validate_status_fields(case: &CaseRecord) -> Result<(), String> {
    match case.status {
        CaseStatus::Built => {
            if case.exit_code != Some(0) {
                return Err(format!("built case {} must have exit_code 0", case.case_id));
            }
            if case.exception_type.is_some() {
                return Err(format!(
                    "built case {} must have a null exception_type",
                    case.case_id
                ));
            }
            if case.excluded_reason.is_some() {
                return Err(format!(
                    "built case {} has an excluded reason",
                    case.case_id
                ));
            }
            Ok(())
        }
        CaseStatus::BuildError => {
            if case.exit_code.is_none() || case.exit_code == Some(0) {
                return Err(format!(
                    "build-error case {} must have a nonzero exit_code",
                    case.case_id
                ));
            }
            if case.exception_type.as_deref() == Some("") {
                return Err(format!(
                    "build-error case {} has an empty exception_type",
                    case.case_id
                ));
            }
            if case.excluded_reason.is_some() {
                return Err(format!(
                    "build-error case {} has an excluded reason",
                    case.case_id
                ));
            }
            Ok(())
        }
        CaseStatus::ReferenceCrash => {
            if case.exit_code.is_none() || case.exit_code == Some(0) {
                return Err(format!(
                    "reference-crash case {} must have a nonzero exit_code",
                    case.case_id
                ));
            }
            if case.exception_type.as_deref().is_none_or(str::is_empty) {
                return Err(format!(
                    "reference-crash case {} must have a nonempty exception_type",
                    case.case_id
                ));
            }
            if case.excluded_reason.is_some() {
                return Err(format!(
                    "reference-crash case {} has an excluded reason",
                    case.case_id
                ));
            }
            Ok(())
        }
        status if status.is_excluded() => {
            if case.exit_code.is_some() {
                return Err(format!("excluded case {} has an exit_code", case.case_id));
            }
            if case.exception_type.is_some() {
                return Err(format!(
                    "excluded case {} must have a null exception_type",
                    case.case_id
                ));
            }
            if case.excluded_reason.is_none() {
                return Err(format!("excluded case {} has no reason", case.case_id));
            }
            if !case.warnings.is_empty() || !case.input_files.is_empty() || !case.files.is_empty() {
                return Err(format!(
                    "excluded case {} has captured artifacts",
                    case.case_id
                ));
            }
            Ok(())
        }
        _ => {
            if case.status.is_runnable() && case.excluded_reason.is_some() {
                return Err(format!(
                    "runnable case {} has an excluded reason",
                    case.case_id
                ));
            }
            Ok(())
        }
    }
}

fn validate_file_records_sorted(records: &[FileRecord], field: &str) -> Result<(), String> {
    let mut previous: Option<&str> = None;
    let mut logical_paths = BTreeSet::new();
    for record in records {
        validate_relative_path(&record.logical_path, &format!("{field}.logical_path"))?;
        validate_relative_path(&record.storage_path, &format!("{field}.storage_path"))?;
        if !logical_paths.insert(record.logical_path.as_str()) {
            return Err(format!(
                "duplicate logical path in {field}: {}",
                record.logical_path
            ));
        }
        if let Some(previous) = previous {
            if record.logical_path.as_str() < previous {
                return Err(format!("{field} are not sorted"));
            }
        }
        previous = Some(&record.logical_path);
    }
    Ok(())
}

fn validate_relative_path(value: &str, field: &str) -> Result<(), String> {
    if value.is_empty()
        || value.starts_with('/')
        || value.starts_with('\\')
        || value.contains('\\')
        || (value.len() >= 2 && value.as_bytes()[1] == b':')
    {
        return Err(format!("{field} is not a relative slash path: {value:?}"));
    }
    let path = Path::new(value);
    for component in path.components() {
        match component {
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(format!("{field} contains an escape: {value:?}"));
            }
            Component::Normal(_) => {}
        }
    }
    if value.split('/').any(|component| component.is_empty()) {
        return Err(format!("{field} contains an empty component: {value:?}"));
    }
    Ok(())
}

fn validate_sha256(value: &str, field: &str) -> Result<(), String> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("{field} is not a SHA-256 hex digest: {value:?}"));
    }
    Ok(())
}

fn profile_name_is_local_needs(profile: &str) -> bool {
    profile == "local_needs"
}

fn reject_symlink_components(root: &Path, path: &Path) -> Result<(), String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| format!("path escapes root: {}", path.display()))?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        if let Component::Normal(part) = component {
            current.push(part);
            if fs::symlink_metadata(&current)
                .map(|metadata| metadata.file_type().is_symlink())
                .unwrap_or(false)
            {
                return Err(format!("symlink in captured path: {}", current.display()));
            }
        }
    }
    Ok(())
}

fn validate_reverse_artifacts(
    profile_root: &Path,
    expected: &BTreeSet<String>,
) -> Result<(), String> {
    for directory in ["inputs", "refs", "blobs"] {
        let root = profile_root.join(directory);
        if !root.exists() {
            continue;
        }
        let mut stack = vec![root];
        while let Some(current) = stack.pop() {
            for entry in fs::read_dir(&current)
                .map_err(|error| format!("walk {}: {error}", current.display()))?
            {
                let entry = entry.map_err(|error| format!("read directory entry: {error}"))?;
                let path = entry.path();
                if entry
                    .file_type()
                    .map_err(|error| error.to_string())?
                    .is_dir()
                {
                    stack.push(path);
                } else if entry
                    .file_type()
                    .map_err(|error| error.to_string())?
                    .is_file()
                {
                    let relative = path
                        .strip_prefix(profile_root)
                        .map_err(|error| error.to_string())?
                        .to_string_lossy()
                        .replace(std::path::MAIN_SEPARATOR, "/");
                    if !expected.contains(&relative) {
                        return Err(format!("unreferenced artifact {relative}"));
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn canonical_hash(entries: &[(String, String)]) -> String {
    let mut sorted = entries.to_vec();
    sorted.sort();
    let mut payload = String::new();
    for (path, digest) in sorted {
        payload.push_str(&path);
        payload.push('\0');
        payload.push_str(&digest);
        payload.push('\n');
    }
    sha256_hex(payload.as_bytes())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn policy_for_path(logical_path: &str) -> Policy {
    if logical_path == "searchindex.js" {
        Policy::SearchIndex
    } else if logical_path.rsplit('/').next() == Some("needs.json") {
        Policy::NeedsJson
    } else if logical_path.rsplit('/').next() == Some("schema_violations.json") {
        Policy::NeedsSchemaReport
    } else if logical_path == "objects.inv" {
        Policy::ObjectsInventory
    } else if logical_path.ends_with(".buildinfo") {
        Policy::ExactBytes
    } else if logical_path.starts_with("_sources/")
        || [".html", ".css", ".js", ".json", ".xml", ".txt"]
            .iter()
            .any(|suffix| logical_path.ends_with(suffix))
    {
        Policy::TextCrlf
    } else {
        Policy::ExactBytes
    }
}

pub fn compare_file(
    logical_path: &str,
    expected: &[u8],
    actual: &[u8],
    source_root: Option<&Path>,
) -> Vec<Diagnostic> {
    match policy_for_path(logical_path) {
        Policy::SearchIndex => compare_json_file(
            logical_path,
            expected,
            actual,
            "searchindex-value",
            "invalid-searchindex",
            true,
            source_root,
        ),
        Policy::NeedsJson => compare_json_file(
            logical_path,
            expected,
            actual,
            "needs-json-value",
            "invalid-needs-json",
            false,
            None,
        ),
        Policy::ObjectsInventory => compare_inventory_file(logical_path, expected, actual),
        Policy::TextCrlf | Policy::NeedsSchemaReport => {
            let mut expected = normalize_crlf(expected);
            let mut actual = replace_source_root_token(&normalize_crlf(actual), source_root, true);
            if logical_path.ends_with(".html") {
                actual = replace_escaped_source_root(&actual, source_root);
            }
            if policy_for_path(logical_path) == Policy::NeedsSchemaReport {
                expected = zero_schema_timings(&expected);
                actual = zero_schema_timings(&actual);
            }
            if expected == actual {
                Vec::new()
            } else {
                vec![value_diagnostic(
                    "text-value",
                    logical_path,
                    &expected,
                    &actual,
                )]
            }
        }
        Policy::ExactBytes => {
            if expected == actual {
                Vec::new()
            } else {
                vec![value_diagnostic(
                    "bytes-value",
                    logical_path,
                    expected,
                    actual,
                )]
            }
        }
    }
}

pub fn compare_warnings(
    expected: &[u8],
    actual: &[u8],
    expected_source_root: Option<&Path>,
    actual_source_root: Option<&Path>,
) -> Vec<Diagnostic> {
    compare_warnings_with_roots(
        expected,
        actual,
        expected_source_root.map(|source_root| WarningRoots {
            source_root: Some(source_root),
            output_root: None,
            doctree_root: None,
            case_root: None,
        }),
        actual_source_root.map(|source_root| WarningRoots {
            source_root: Some(source_root),
            output_root: None,
            doctree_root: None,
            case_root: None,
        }),
    )
}

pub fn compare_warnings_with_roots(
    expected: &[u8],
    actual: &[u8],
    expected_roots: Option<WarningRoots<'_>>,
    actual_roots: Option<WarningRoots<'_>>,
) -> Vec<Diagnostic> {
    let expected = normalize_warning_bytes_with_roots(expected, expected_roots);
    let actual = normalize_warning_bytes_with_roots(actual, actual_roots);
    if expected == actual {
        Vec::new()
    } else {
        vec![value_diagnostic(
            "warning",
            "warnings",
            expected.as_bytes(),
            actual.as_bytes(),
        )]
    }
}

/// Compares two output trees file by file, localizing each mismatch with the
/// per-path diagnoser, and reports a differing build-status class.
///
/// This is the one comparator behind the exhaustive report; `source_root`
/// is Ultra's input directory, whose spelling is normalized to `<SRCDIR>`.
pub fn compare_trees(
    expected: &BTreeMap<String, Vec<u8>>,
    actual: &BTreeMap<String, Vec<u8>>,
    expected_status: Option<CaseStatus>,
    actual_status: Option<CaseStatus>,
    source_root: Option<&Path>,
) -> Vec<Diagnostic> {
    let mut paths = BTreeSet::new();
    paths.extend(expected.keys().cloned());
    paths.extend(actual.keys().cloned());
    let mut diagnostics = Vec::new();
    for path in paths {
        match (expected.get(&path), actual.get(&path)) {
            (None, Some(actual)) => diagnostics.push(Diagnostic {
                category: "unexpected-file".to_string(),
                logical_path: path,
                first_expected_line: None,
                expected: String::new(),
                actual: display_bytes(actual),
                detail: "file exists only in actual output".to_string(),
            }),
            (Some(expected), None) => diagnostics.push(Diagnostic {
                category: "missing-file".to_string(),
                logical_path: path,
                first_expected_line: Some(1),
                expected: display_bytes(expected),
                actual: String::new(),
                detail: "file exists only in expected output".to_string(),
            }),
            (Some(expected), Some(actual)) => {
                diagnostics.extend(mismatch_diagnostics_with_source_root(
                    &path,
                    expected,
                    actual,
                    source_root,
                ));
            }
            (None, None) => unreachable!(),
        }
    }
    if let (Some(expected), Some(actual)) = (expected_status, actual_status) {
        let expected_is_error = expected == CaseStatus::BuildError;
        let actual_is_error = actual == CaseStatus::BuildError;
        if expected_is_error != actual_is_error {
            diagnostics.push(Diagnostic {
                category: "status".to_string(),
                logical_path: String::new(),
                first_expected_line: None,
                expected: status_name(expected).to_string(),
                actual: status_name(actual).to_string(),
                detail: "build status class differs".to_string(),
            });
        }
    }
    diagnostics.sort_by(diagnostic_order);
    diagnostics
}

fn compare_json_file(
    logical_path: &str,
    expected: &[u8],
    actual: &[u8],
    value_category: &str,
    invalid_category: &str,
    searchindex_wrapper: bool,
    actual_source_root: Option<&Path>,
) -> Vec<Diagnostic> {
    let expected_value = match parse_json_value(expected, searchindex_wrapper) {
        Ok(value) => value,
        Err(error) => {
            return vec![invalid_diagnostic(
                invalid_category,
                logical_path,
                format!("expected JSON is invalid: {error}"),
            )]
        }
    };
    let actual = if searchindex_wrapper {
        replace_source_root_token(actual, actual_source_root, true)
    } else {
        actual.to_vec()
    };
    let mut actual_value = match parse_json_value(&actual, searchindex_wrapper) {
        Ok(value) => value,
        Err(error) => {
            return vec![invalid_diagnostic(
                invalid_category,
                logical_path,
                format!("actual JSON is invalid: {error}"),
            )]
        }
    };
    if searchindex_wrapper {
        normalize_searchindex_source_root(&mut actual_value, &expected_value, actual_source_root);
    }
    if expected_value == actual_value {
        Vec::new()
    } else {
        vec![value_diagnostic(
            value_category,
            logical_path,
            serde_json::to_string_pretty(&expected_value)
                .unwrap_or_default()
                .as_bytes(),
            serde_json::to_string_pretty(&actual_value)
                .unwrap_or_default()
                .as_bytes(),
        )]
    }
}

pub fn parse_json_value(bytes: &[u8], searchindex_wrapper: bool) -> Result<Value, String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => normalize_crlf(text.as_bytes()),
        Err(error) => {
            return Err(format!("not UTF-8: {error}"));
        }
    };
    let text = String::from_utf8(text).map_err(|error| error.to_string())?;
    let payload = if searchindex_wrapper {
        // Sphinx writes `Search.setIndex(...)` without a trailing semicolon;
        // Ultra may append one.
        let trimmed = text.trim_end();
        let prefix = "Search.setIndex(";
        let Some(inner) = trimmed
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(';').or(Some(rest)))
            .and_then(|rest| rest.strip_suffix(')'))
        else {
            return Err("missing Search.setIndex(...) wrapper".to_string());
        };
        inner
    } else {
        text.as_str()
    };
    serde_json::from_str(payload).map_err(|error| error.to_string())
}

fn compare_inventory_file(logical_path: &str, expected: &[u8], actual: &[u8]) -> Vec<Diagnostic> {
    let expected_inventory = match parse_inventory(expected) {
        Ok(value) => value,
        Err(error) => {
            return vec![invalid_diagnostic(
                "invalid-objects-inventory",
                logical_path,
                format!("expected inventory is invalid: {error}"),
            )]
        }
    };
    let actual_inventory = match parse_inventory(actual) {
        Ok(value) => value,
        Err(error) => {
            return vec![invalid_diagnostic(
                "invalid-objects-inventory",
                logical_path,
                format!("actual inventory is invalid: {error}"),
            )]
        }
    };
    if expected_inventory == actual_inventory {
        Vec::new()
    } else {
        vec![value_diagnostic(
            "objects-inventory-value",
            logical_path,
            format_inventory(&expected_inventory).as_bytes(),
            format_inventory(&actual_inventory).as_bytes(),
        )]
    }
}

/// Parses a version-2 `objects.inv` as Sphinx 9.1.0's own loader reads its
/// records (`SP/sphinx/util/inventory.py:113-128`), returning the four header
/// lines and the records, in the order of the file.
///
/// Only a bad header or an undecodable payload (zlib or UTF-8) makes an
/// inventory invalid. Every payload line becomes a record. The parsed records
/// are exactly the lines the loader reads a record from whose canonical
/// re-join, `{name} {domain_role} {priority} {uri} {display_name}`, equals the
/// line; every other line is kept verbatim as an opaque raw record compared
/// byte for byte (`parse_inventory_record`). Either way two records are equal
/// exactly when their lines are. Lines are read one at a time: the loader's
/// skip of a `py:module` line whose module an earlier line already recorded
/// (`:129-134`) is not modelled, and such a line is parsed here like any
/// other.
pub fn parse_inventory(bytes: &[u8]) -> Result<(Vec<u8>, Vec<InventoryRecord>), String> {
    const HEADER: &[u8] = b"# Sphinx inventory version 2\n# Project: ";
    if !bytes.starts_with(HEADER) {
        return Err("missing Sphinx inventory header".to_string());
    }
    let mut newline_positions = Vec::new();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            newline_positions.push(index + 1);
            if newline_positions.len() == 4 {
                break;
            }
        }
    }
    if newline_positions.len() != 4 {
        return Err("inventory has fewer than four header lines".to_string());
    }
    let header_end = newline_positions[3];
    let header = bytes[..header_end].to_vec();
    let mut decoder = ZlibDecoder::new(Cursor::new(&bytes[header_end..]));
    let mut records_text = String::new();
    decoder
        .read_to_string(&mut records_text)
        .map_err(|error| format!("zlib decode failed: {error}"))?;
    // The loader iterates `str.splitlines()`: a CRLF pair is one line break,
    // and a final line break opens no empty line.
    let records_text = records_text.replace("\r\n", "\n");
    let mut lines = records_text
        .split([
            '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ])
        .collect::<Vec<_>>();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let records = lines.into_iter().map(parse_inventory_record).collect();
    Ok((header, records))
}

/// Reads one payload line as the loader does (`SP/sphinx/util/inventory.py:115-128`):
/// the right-stripped line must match the record pattern with a `domain:type`
/// role, and the priority, which the loader keeps as text, must fit an `i32`.
/// The record is kept only if its canonical re-join (`inventory_record_text`)
/// is the unstripped line itself: the pattern absorbs whitespace at field
/// boundaries and the strip drops trailing whitespace, so a record read from
/// any other line would compare equal to lines with different bytes. Every
/// other line, including every line the loader skips, stays raw.
fn parse_inventory_record(line: &str) -> InventoryRecord {
    // Python's `\s` (`str.isspace`) is Unicode `White_Space`, which is Rust's
    // `\s`, plus U+001C..=U+001F.
    const SPACE: &str = r"[\s\x1C-\x1F]";
    const NON_SPACE: &str = r"[^\s\x1C-\x1F]";
    // `(.+?)\s+(\S+)\s+(-?\d+)\s+?(\S*)\s+(.*)`, anchored at the start as
    // `re.match` anchors it.
    static RECORD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"^(.+?){SPACE}+({NON_SPACE}+){SPACE}+(-?\d+){SPACE}+?({NON_SPACE}*){SPACE}+(.*)"
        ))
        .expect("valid inventory record pattern")
    });
    let stripped =
        line.trim_end_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c));
    RECORD
        .captures(stripped)
        .filter(|fields| fields[2].contains(':'))
        .and_then(|fields| {
            Some(InventoryRecord {
                name: fields[1].to_string(),
                domain_role: fields[2].to_string(),
                priority: fields[3].parse().ok()?,
                uri: fields[4].to_string(),
                display_name: fields[5].to_string(),
                raw: None,
            })
        })
        .filter(|record| inventory_record_text(record) == line)
        .unwrap_or_else(|| InventoryRecord {
            name: String::new(),
            domain_role: String::new(),
            priority: 0,
            uri: String::new(),
            display_name: String::new(),
            raw: Some(line.to_string()),
        })
}

fn format_inventory(inventory: &(Vec<u8>, Vec<InventoryRecord>)) -> String {
    let header = String::from_utf8_lossy(&inventory.0);
    let records = inventory
        .1
        .iter()
        .map(inventory_record_text)
        .collect::<Vec<_>>()
        .join("\n");
    format!("{header}{records}")
}

fn normalize_warning_bytes_with_roots(bytes: &[u8], roots: Option<WarningRoots<'_>>) -> String {
    let mut normalized = normalize_crlf(bytes);
    if let Some(roots) = roots {
        let mut replacements = [
            (roots.source_root, b"<SRCDIR>".as_slice()),
            (roots.output_root, b"<OUTDIR>".as_slice()),
            (roots.doctree_root, b"<DOCTREEDIR>".as_slice()),
            (roots.case_root, b"<CASEDIR>".as_slice()),
        ];
        replacements
            .sort_by_key(|(root, _)| root.map(|root| root.as_os_str().len()).unwrap_or_default());
        for (root, token) in replacements.into_iter().rev() {
            if let Some(root) = root {
                normalized = replace_path_token(&normalized, root, token, true);
            }
        }
    }
    let normalized = replace_sphinx_error_logs(&normalized);
    let normalized = String::from_utf8_lossy(&normalized);
    reduce_sphinx_error_report(&normalized)
}

fn reduce_sphinx_error_report(warnings: &str) -> String {
    let lines = warnings.split_inclusive('\n').collect::<Vec<_>>();
    let header_index = lines.iter().position(|line| {
        let line = line.trim_end_matches(['\r', '\n']);
        let Some(prefix) = line.strip_suffix(" error!") else {
            return false;
        };
        !prefix.is_empty()
            && prefix
                .chars()
                .all(|character| character.is_ascii_alphabetic() || character == ' ')
    });
    let report_start = header_index.or_else(|| {
        lines.iter().enumerate().find_map(|(index, line)| {
            (line.trim_end_matches(['\r', '\n']) == "Versions"
                && lines
                    .get(index + 1)
                    .is_some_and(|line| line.trim_end_matches(['\r', '\n']) == "========"))
            .then_some(index)
        })
    });
    let Some(report_start) = report_start else {
        return warnings.to_string();
    };
    let Some(traceback_index) =
        lines
            .iter()
            .enumerate()
            .skip(report_start + 1)
            .find_map(|(index, line)| {
                (line.trim_end_matches(['\r', '\n']) == "Traceback").then_some(index)
            })
    else {
        return warnings.to_string();
    };
    let Some(exception_index) = lines
        .iter()
        .enumerate()
        .skip(traceback_index + 1)
        .rev()
        .find_map(|(index, line)| is_exception_message_line(line).then_some(index))
    else {
        return warnings.to_string();
    };
    let mut exception_end = exception_index + 1;
    while exception_end < lines.len()
        && !lines[exception_end].trim().is_empty()
        && lines[exception_end].starts_with("    ")
    {
        exception_end += 1;
    }
    let prefix = lines[..report_start].concat();
    let exception = lines[exception_index..exception_end]
        .concat()
        .trim_end_matches(['\r', '\n'])
        .to_string();
    let Some(header_index) = header_index else {
        return format!("{prefix}{exception}\n");
    };
    let header = lines[header_index].trim_end_matches(['\r', '\n']);
    format!("{prefix}{header}\n\n{exception}\n")
}

fn is_exception_message_line(line: &str) -> bool {
    let line = line.trim_end_matches(['\r', '\n']);
    let Some(type_name) = line
        .strip_prefix("    ")
        .and_then(|line| line.split_once(':').map(|(name, _)| name))
    else {
        return false;
    };
    !type_name.is_empty()
        && type_name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '.'))
        && type_name
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_alphabetic() || character == '_')
}

/// The search-index token Sphinx indexes for the source directory.
///
/// The oracle runner indexes `<SRCDIR>` wherever page text quotes the
/// absolute source directory (a kept system message, for example), so a
/// reference never carries the components of the generating machine's path.
/// This term is what that token becomes after Sphinx's `\w+` split and
/// lower-casing.
const SRCDIR_TERM: &str = "srcdir";

/// Rewrites Ultra's search index the way the oracle runner rewrote Sphinx's:
/// in every document where the reference indexed `srcdir`, the terms that
/// Ultra derived from its own absolute source directory are replaced by
/// `srcdir`.
///
/// Ultra's terms are stems, so a path component matches a term when the
/// term is the component itself, a suffix-stripped prefix of it (at most
/// four characters shorter), or its Snowball `y`-to-`i` form.  Only
/// documents the reference marks are touched, and `srcdir` is added only
/// where such a term was removed, so a document whose page lacks the
/// quoted path keeps its visible mismatch.
pub fn normalize_searchindex_source_root(
    actual: &mut Value,
    expected: &Value,
    source_root: Option<&Path>,
) {
    let Some(source_root) = source_root else {
        return;
    };
    let components = source_root
        .to_string_lossy()
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .filter(|component| !component.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<BTreeSet<_>>();
    for key in ["terms", "titleterms"] {
        let marked_docs = expected
            .get(key)
            .and_then(|terms| terms.get(SRCDIR_TERM))
            .map(posting_docs)
            .unwrap_or_default();
        if marked_docs.is_empty() {
            continue;
        }
        let Some(terms) = actual.get_mut(key).and_then(Value::as_object_mut) else {
            continue;
        };
        let mut rewritten_docs = BTreeSet::new();
        let mut removed_terms = Vec::new();
        for (term, postings) in terms.iter_mut() {
            if term == SRCDIR_TERM
                || !components
                    .iter()
                    .any(|component| stem_matches_component(term, component))
            {
                continue;
            }
            let docs = posting_docs(postings);
            let kept = docs
                .iter()
                .copied()
                .filter(|doc| !marked_docs.contains(doc))
                .collect::<BTreeSet<_>>();
            if kept.len() == docs.len() {
                continue;
            }
            rewritten_docs.extend(docs.difference(&kept).copied());
            if kept.is_empty() {
                removed_terms.push(term.clone());
            } else {
                *postings = docs_posting(&kept);
            }
        }
        for term in removed_terms {
            terms.remove(&term);
        }
        if !rewritten_docs.is_empty() {
            let mut docs = terms.get(SRCDIR_TERM).map(posting_docs).unwrap_or_default();
            docs.extend(rewritten_docs);
            terms.insert(SRCDIR_TERM.to_string(), docs_posting(&docs));
        }
    }
}

fn stem_matches_component(term: &str, component: &str) -> bool {
    if term == component {
        return true;
    }
    if let Some(rest) = component.strip_prefix(term) {
        return rest.len() <= 4;
    }
    term.strip_suffix('i')
        .and_then(|stem| component.strip_prefix(stem))
        .is_some_and(|rest| rest.starts_with('y') && rest.len() <= 5)
}

fn posting_docs(postings: &Value) -> BTreeSet<u64> {
    match postings {
        Value::Number(number) => number.as_u64().into_iter().collect(),
        Value::Array(items) => items.iter().filter_map(Value::as_u64).collect(),
        _ => BTreeSet::new(),
    }
}

fn docs_posting(docs: &BTreeSet<u64>) -> Value {
    if docs.len() == 1 {
        Value::from(*docs.iter().next().expect("one document"))
    } else {
        Value::Array(docs.iter().map(|doc| Value::from(*doc)).collect())
    }
}

fn replace_source_root_token(
    bytes: &[u8],
    source_root: Option<&Path>,
    json_escaped: bool,
) -> Vec<u8> {
    let Some(source_root) = source_root else {
        return bytes.to_vec();
    };
    replace_path_token(bytes, source_root, b"<SRCDIR>", json_escaped)
}

/// Replaces the source directory as a page spells it: HTML-escaped as
/// docutils' `encode` escapes text, which the title of a system message holds.
/// A root without a character to escape has no second spelling.
fn replace_escaped_source_root(bytes: &[u8], source_root: Option<&Path>) -> Vec<u8> {
    let Some(source_root) = source_root else {
        return bytes.to_vec();
    };
    let printed = source_root.to_string_lossy();
    let escaped = printed
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('>', "&gt;")
        .replace('@', "&#64;");
    if escaped == printed {
        return bytes.to_vec();
    }
    replace_path_token(bytes, Path::new(&escaped), b"<SRCDIR>", false)
}

fn replace_path_token(bytes: &[u8], root: &Path, token: &[u8], json_escaped: bool) -> Vec<u8> {
    let root = root.to_string_lossy();
    if root.is_empty() {
        return bytes.to_vec();
    }
    let mut spellings = vec![root.to_string()];
    let slash = root.replace('\\', "/");
    if slash != root {
        spellings.push(slash);
    }
    if json_escaped && root.contains('\\') {
        spellings.push(root.replace('\\', "\\\\"));
    }
    spellings.sort_by_key(|spelling| spelling.len());
    spellings
        .into_iter()
        .rev()
        .fold(bytes.to_vec(), |bytes, spelling| {
            replace_token(&bytes, spelling.as_bytes(), token)
        })
}

fn replace_sphinx_error_logs(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        let Some(relative) = bytes[cursor..]
            .windows(b"sphinx-err-".len())
            .position(|window| window == b"sphinx-err-")
        else {
            output.extend_from_slice(&bytes[cursor..]);
            break;
        };
        let marker = cursor + relative;
        let start = bytes[..marker]
            .iter()
            .rposition(|byte| byte.is_ascii_whitespace())
            .map_or(0, |index| index + 1);
        let end = bytes[marker..]
            .iter()
            .position(|byte| byte.is_ascii_whitespace())
            .map_or(bytes.len(), |index| marker + index);
        let candidate = &bytes[start..end];
        let absolute = candidate.starts_with(b"/")
            || (candidate.len() >= 3
                && candidate[1] == b':'
                && matches!(candidate[2], b'/' | b'\\'));
        if absolute && candidate.ends_with(b".log") {
            output.extend_from_slice(&bytes[cursor..start]);
            output.extend_from_slice(b"<SPHINX_ERR_LOG>");
            cursor = end;
        } else {
            output.extend_from_slice(&bytes[cursor..marker + b"sphinx-err-".len()]);
            cursor = marker + b"sphinx-err-".len();
        }
    }
    output
}

fn replace_token(bytes: &[u8], token: &[u8], replacement: &[u8]) -> Vec<u8> {
    if token.is_empty() {
        return bytes.to_vec();
    }
    let mut output = Vec::with_capacity(bytes.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        let matches = bytes[cursor..].starts_with(token);
        let boundary = bytes.get(cursor + token.len()).is_none_or(|byte| {
            *byte == b'/'
                || *byte == b'\\'
                || !byte.is_ascii_alphanumeric() && !matches!(*byte, b'.' | b'_' | b'-')
        });
        if matches && boundary {
            output.extend_from_slice(replacement);
            cursor += token.len();
        } else {
            output.push(bytes[cursor]);
            cursor += 1;
        }
    }
    output
}

/// Zeroes the validation duration and needs-per-second rate sphinx-needs
/// writes into `schema_violations.json`, exactly as `zero_schema_timings`
/// in `tools/gen_html_oracle.py` does for the reference.
pub fn zero_schema_timings(bytes: &[u8]) -> Vec<u8> {
    static PATTERNS: LazyLock<[(regex::bytes::Regex, &[u8]); 3]> = LazyLock::new(|| {
        [
            (
                regex::bytes::Regex::new(
                    r"(Schema validation completed with \d+ warning\(s\) in )\d+\.\d+( seconds\.)",
                )
                .expect("valid regex"),
                b"${1}0.000${2}",
            ),
            (
                regex::bytes::Regex::new(r"(Validated )\d+(?:\.\d+)?( needs/s\.)")
                    .expect("valid regex"),
                b"${1}0${2}",
            ),
            (
                regex::bytes::Regex::new(r#"("validated_needs_per_second": )\d+(?:\.\d+)?"#)
                    .expect("valid regex"),
                b"${1}0",
            ),
        ]
    });
    let mut output = bytes.to_vec();
    for (pattern, replacement) in PATTERNS.iter() {
        output = pattern.replace_all(&output, *replacement).into_owned();
    }
    output
}

/// Folds CRLF and lone CR to LF, matching the generator's text policy.
fn normalize_crlf(bytes: &[u8]) -> Vec<u8> {
    let mut normalized = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' {
            normalized.push(b'\n');
            index += if bytes.get(index + 1) == Some(&b'\n') {
                2
            } else {
                1
            };
        } else {
            normalized.push(bytes[index]);
            index += 1;
        }
    }
    normalized
}

fn value_diagnostic(
    category: &str,
    logical_path: &str,
    expected: &[u8],
    actual: &[u8],
) -> Diagnostic {
    let expected = display_bytes(expected);
    let actual = display_bytes(actual);
    Diagnostic {
        category: category.to_string(),
        logical_path: logical_path.to_string(),
        first_expected_line: first_difference_line(&expected, &actual),
        expected,
        actual,
        detail: "normalized values differ".to_string(),
    }
}

fn invalid_diagnostic(category: &str, logical_path: &str, detail: String) -> Diagnostic {
    Diagnostic {
        category: category.to_string(),
        logical_path: logical_path.to_string(),
        first_expected_line: None,
        expected: String::new(),
        actual: String::new(),
        detail,
    }
}

fn display_bytes(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn first_difference_line(expected: &str, actual: &str) -> Option<usize> {
    first_differing_line(expected, actual).map(|(line, _, _)| line)
}

pub fn status_name(status: CaseStatus) -> &'static str {
    match status {
        CaseStatus::Built => "built",
        CaseStatus::BuildError => "build-error",
        CaseStatus::ReferenceCrash => "reference-crash",
        CaseStatus::ExcludedNetwork => "excluded-network",
        CaseStatus::ExcludedPlantuml => "excluded-plantuml",
    }
}

fn diagnostic_order(left: &Diagnostic, right: &Diagnostic) -> std::cmp::Ordering {
    left.logical_path
        .cmp(&right.logical_path)
        .then_with(|| left.category.cmp(&right.category))
        .then_with(|| left.first_expected_line.cmp(&right.first_expected_line))
        .then_with(|| left.detail.cmp(&right.detail))
}

pub fn diagnose_html(expected: &str, actual: &str) -> Diagnostic {
    let expected = String::from_utf8_lossy(&normalize_crlf(expected.as_bytes())).into_owned();
    let actual = String::from_utf8_lossy(&normalize_crlf(actual.as_bytes())).into_owned();
    let expected_regions = split_html_regions(&expected);
    let actual_regions = split_actual_html_regions(&actual);
    let (expected_regions, actual_regions) = match (expected_regions, actual_regions) {
        (Some(expected), Some(actual)) => (expected, actual),
        _ => {
            return Diagnostic {
                category: "html-unstructured".to_string(),
                logical_path: String::new(),
                first_expected_line: first_difference_line(&expected, &actual),
                expected: expected.clone(),
                actual: actual.clone(),
                detail: unified_diff(&expected, &actual),
            }
        }
    };
    let body_differs = expected_regions.body != actual_regions.body;
    let chrome_differs = expected_regions.chrome != actual_regions.chrome;
    let category = if body_differs && actual_regions.fallback {
        "html-body-fallback"
    } else {
        match (body_differs, chrome_differs) {
            (true, false) => "html-body",
            (false, true) => "html-chrome",
            (true, true) => "html-both",
            (false, false) => "html-body",
        }
    };
    let mut detail = String::new();
    if body_differs {
        detail.push_str(&unified_diff(&expected_regions.body, &actual_regions.body));
    }
    if chrome_differs && !actual_regions.fallback {
        if !detail.is_empty() {
            detail.push('\n');
        }
        detail.push_str(&unified_diff(
            &expected_regions.chrome,
            &actual_regions.chrome,
        ));
    }
    Diagnostic {
        category: category.to_string(),
        logical_path: String::new(),
        first_expected_line: first_difference_line(&expected, &actual),
        expected,
        actual,
        detail: cap_text(&detail),
    }
}

pub fn diagnose_needs_json(expected: &Value, actual: &Value) -> Vec<Diagnostic> {
    let (expected_object, actual_object) = match (expected.as_object(), actual.as_object()) {
        (Some(expected), Some(actual)) => (expected, actual),
        _ => {
            return vec![invalid_diagnostic(
                "needs-json-path",
                "",
                "needs.json root must be an object".to_string(),
            )]
        }
    };
    let expected_versions = match expected_object.get("versions").and_then(Value::as_array) {
        Some(versions) => versions,
        None => {
            return vec![invalid_diagnostic(
                "needs-json-path",
                "versions",
                "versions must be an array".to_string(),
            )]
        }
    };
    let actual_versions = match actual_object.get("versions").and_then(Value::as_array) {
        Some(versions) => versions,
        None => {
            return vec![invalid_diagnostic(
                "needs-json-path",
                "versions",
                "versions must be an array".to_string(),
            )]
        }
    };
    let mut diagnostics = Vec::new();
    diagnostics.extend(diagnose_object_keys(
        expected_object,
        actual_object,
        "needs-top-level",
        "",
    ));
    if expected_versions.len() != actual_versions.len() {
        diagnostics.push(Diagnostic {
            category: "needs-top-level".to_string(),
            logical_path: "versions".to_string(),
            first_expected_line: None,
            expected: expected_versions.len().to_string(),
            actual: actual_versions.len().to_string(),
            detail: "version array lengths differ".to_string(),
        });
    }
    for index in 0..expected_versions.len().min(actual_versions.len()) {
        let expected_version = match expected_versions[index].as_object() {
            Some(version) => version,
            None => {
                diagnostics.push(invalid_diagnostic(
                    "needs-json-path",
                    &format!("versions[{index}]"),
                    "version must be an object".to_string(),
                ));
                continue;
            }
        };
        let actual_version = match actual_versions[index].as_object() {
            Some(version) => version,
            None => {
                diagnostics.push(invalid_diagnostic(
                    "needs-json-path",
                    &format!("versions[{index}]"),
                    "version must be an object".to_string(),
                ));
                continue;
            }
        };
        diagnostics.extend(diagnose_object_keys(
            expected_version,
            actual_version,
            "needs-top-level",
            &format!("versions[{index}]"),
        ));
        let expected_needs = match expected_version.get("needs").and_then(Value::as_object) {
            Some(needs) => needs,
            None => {
                diagnostics.push(invalid_diagnostic(
                    "needs-json-path",
                    &format!("versions[{index}].needs"),
                    "needs must be an object".to_string(),
                ));
                continue;
            }
        };
        let actual_needs = match actual_version.get("needs").and_then(Value::as_object) {
            Some(needs) => needs,
            None => {
                diagnostics.push(invalid_diagnostic(
                    "needs-json-path",
                    &format!("versions[{index}].needs"),
                    "needs must be an object".to_string(),
                ));
                continue;
            }
        };
        let mut need_ids = BTreeSet::new();
        need_ids.extend(expected_needs.keys().cloned());
        need_ids.extend(actual_needs.keys().cloned());
        for need_id in need_ids {
            let path = format!("versions[{index}].needs[{:?}]", need_id);
            match (expected_needs.get(&need_id), actual_needs.get(&need_id)) {
                (Some(expected_need), None) => diagnostics.push(Diagnostic {
                    category: "missing-need".to_string(),
                    logical_path: path,
                    first_expected_line: None,
                    expected: json_compact(expected_need),
                    actual: String::new(),
                    detail: "need is absent from actual output".to_string(),
                }),
                (None, Some(actual_need)) => diagnostics.push(Diagnostic {
                    category: "extra-need".to_string(),
                    logical_path: path,
                    first_expected_line: None,
                    expected: String::new(),
                    actual: json_compact(actual_need),
                    detail: "need exists only in actual output".to_string(),
                }),
                (Some(expected_need), Some(actual_need)) => {
                    let (expected_need, actual_need) =
                        match (expected_need.as_object(), actual_need.as_object()) {
                            (Some(expected), Some(actual)) => (expected, actual),
                            _ => {
                                diagnostics.push(invalid_diagnostic(
                                    "needs-json-path",
                                    &path,
                                    "need record must be an object".to_string(),
                                ));
                                continue;
                            }
                        };
                    let mut field_names = BTreeSet::new();
                    field_names.extend(expected_need.keys().cloned());
                    field_names.extend(actual_need.keys().cloned());
                    for field in field_names {
                        let expected_field = expected_need.get(&field);
                        let actual_field = actual_need.get(&field);
                        if expected_field != actual_field {
                            diagnostics.push(Diagnostic {
                                category: "need-field".to_string(),
                                logical_path: path.clone(),
                                first_expected_line: None,
                                expected: expected_field.map(json_compact).unwrap_or_default(),
                                actual: actual_field.map(json_compact).unwrap_or_default(),
                                detail: format!("field {field:?} differs"),
                            });
                        }
                    }
                }
                (None, None) => unreachable!(),
            }
        }
    }
    diagnostics.sort_by(diagnostic_order);
    diagnostics
}

pub fn diagnose_searchindex(expected: &Value, actual: &Value) -> Vec<Diagnostic> {
    let (expected, actual) = match (expected.as_object(), actual.as_object()) {
        (Some(expected), Some(actual)) => (expected, actual),
        _ => {
            return vec![invalid_diagnostic(
                "searchindex-value",
                "searchindex.js",
                "searchindex value must be an object".to_string(),
            )]
        }
    };
    let mut keys = BTreeSet::new();
    keys.extend(expected.keys().cloned());
    keys.extend(actual.keys().cloned());
    let mut diagnostics = Vec::new();
    for key in keys {
        match (expected.get(&key), actual.get(&key)) {
            (Some(expected), None) => diagnostics.push(Diagnostic {
                category: "searchindex-missing-key".to_string(),
                logical_path: key.clone(),
                first_expected_line: None,
                expected: json_compact(expected),
                actual: String::new(),
                detail: format!("searchindex key {key:?} missing from actual"),
            }),
            (None, Some(actual)) => diagnostics.push(Diagnostic {
                category: "searchindex-extra-key".to_string(),
                logical_path: key.clone(),
                first_expected_line: None,
                expected: String::new(),
                actual: json_compact(actual),
                detail: format!("searchindex key {key:?} is extra in actual"),
            }),
            (Some(expected), Some(actual)) if expected != actual => diagnostics.push(Diagnostic {
                category: "searchindex-changed-key".to_string(),
                logical_path: key.clone(),
                first_expected_line: None,
                expected: json_compact(expected),
                actual: json_compact(actual),
                detail: format!("searchindex key {key:?} changed"),
            }),
            (Some(_), Some(_)) | (None, None) => {}
        }
    }
    diagnostics.sort_by(diagnostic_order);
    diagnostics
}

pub fn diagnose_inventory(
    expected: &[InventoryRecord],
    actual: &[InventoryRecord],
) -> Vec<Diagnostic> {
    let expected = expected
        .iter()
        .map(|record| (inventory_identity(record), record))
        .collect::<BTreeMap<_, _>>();
    let actual = actual
        .iter()
        .map(|record| (inventory_identity(record), record))
        .collect::<BTreeMap<_, _>>();
    let mut identities = BTreeSet::new();
    identities.extend(expected.keys().cloned());
    identities.extend(actual.keys().cloned());
    let mut diagnostics = Vec::new();
    for identity in identities {
        match (expected.get(&identity), actual.get(&identity)) {
            (Some(expected), None) => diagnostics.push(Diagnostic {
                category: "inventory-missing-record".to_string(),
                logical_path: identity.0.clone(),
                first_expected_line: None,
                expected: inventory_record_text(expected),
                actual: String::new(),
                detail: "inventory record is absent from actual output".to_string(),
            }),
            (None, Some(actual)) => diagnostics.push(Diagnostic {
                category: "inventory-extra-record".to_string(),
                logical_path: identity.0.clone(),
                first_expected_line: None,
                expected: String::new(),
                actual: inventory_record_text(actual),
                detail: "inventory record exists only in actual output".to_string(),
            }),
            (Some(expected), Some(actual)) if expected != actual => diagnostics.push(Diagnostic {
                category: "inventory-changed-record".to_string(),
                logical_path: identity.0.clone(),
                first_expected_line: None,
                expected: inventory_record_text(expected),
                actual: inventory_record_text(actual),
                detail: "inventory URI or display name changed".to_string(),
            }),
            (Some(_), Some(_)) | (None, None) => {}
        }
    }
    diagnostics.sort_by(diagnostic_order);
    diagnostics
}

pub fn diagnose_warnings(expected: &str, actual: &str) -> Vec<Diagnostic> {
    let expected = String::from_utf8_lossy(&normalize_crlf(expected.as_bytes())).into_owned();
    let actual = String::from_utf8_lossy(&normalize_crlf(actual.as_bytes())).into_owned();
    let expected = expected.lines().collect::<Vec<_>>();
    let actual = actual.lines().collect::<Vec<_>>();
    let mut diagnostics = Vec::new();
    for index in 0..expected.len().max(actual.len()) {
        match (expected.get(index), actual.get(index)) {
            (Some(expected), Some(actual)) if expected != actual => diagnostics.push(Diagnostic {
                category: "warning-changed-line".to_string(),
                logical_path: "warnings".to_string(),
                first_expected_line: Some(index + 1),
                expected: (*expected).to_string(),
                actual: (*actual).to_string(),
                detail: "warning line differs".to_string(),
            }),
            (Some(expected), None) => diagnostics.push(Diagnostic {
                category: "warning-missing-line".to_string(),
                logical_path: "warnings".to_string(),
                first_expected_line: Some(index + 1),
                expected: (*expected).to_string(),
                actual: String::new(),
                detail: "warning line is absent from actual output".to_string(),
            }),
            (None, Some(actual)) => diagnostics.push(Diagnostic {
                category: "warning-extra-line".to_string(),
                logical_path: "warnings".to_string(),
                first_expected_line: Some(index + 1),
                expected: String::new(),
                actual: (*actual).to_string(),
                detail: "warning line exists only in actual output".to_string(),
            }),
            (None, None) | (Some(_), Some(_)) => {}
        }
    }
    diagnostics.sort_by(diagnostic_order);
    diagnostics
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Failed,
    All,
}

impl Keep {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::All => "all",
        }
    }
}

pub fn parse_keep(value: Option<&str>) -> Result<Keep, String> {
    match value.unwrap_or("failed") {
        "failed" => Ok(Keep::Failed),
        "all" => Ok(Keep::All),
        other => Err(format!(
            "HTML_ORACLE_KEEP must be failed or all, got {other:?}"
        )),
    }
}

pub fn resolve_ultra_binary(override_value: Option<&str>, default: &str) -> String {
    override_value
        .filter(|value| !value.is_empty())
        .unwrap_or(default)
        .to_string()
}

pub fn rerun_filter(case_key: &str, filter: Option<&str>) -> Option<String> {
    match filter {
        Some(filter) if !case_key.contains(filter) => None,
        _ => Some(case_key.to_string()),
    }
}

#[derive(Debug)]
pub struct FixtureSuite {
    pub profiles: BTreeMap<String, IndexDocument>,
}

pub fn load_fixture_suite(root: &Path) -> Result<FixtureSuite, String> {
    let required = [
        ("core", root.join("core").join("index.json")),
        ("local_needs", root.join("local_needs").join("index.json")),
    ];
    let missing = required
        .iter()
        .filter(|(_, path)| !path.is_file())
        .map(|(profile, path)| format!("{profile}/index.json ({})", path.display()))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!(
            "HTML oracle fixture corpus is missing required ledgers: {}. Generate the profile corpus before running html_oracle_exhaustive.",
            missing.join(", ")
        ));
    }
    let mut profiles = BTreeMap::new();
    for (profile, path) in required {
        let document = IndexDocument::load(&path)?;
        if !document.profiles.contains_key(profile) {
            return Err(format!(
                "{} does not contain its selected profile {profile:?}",
                path.display()
            ));
        }
        profiles.insert(profile.to_string(), document);
    }
    Ok(FixtureSuite { profiles })
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MismatchKey {
    category: String,
    logical_path: String,
    expected_sha256: String,
    actual_sha256: String,
}

#[derive(Debug, Clone, Serialize)]
struct ReportDiagnostic {
    category: String,
    logical_path: String,
    first_expected_line: Option<usize>,
    expected_sha256: String,
    expected_size: usize,
    actual_sha256: String,
    actual_size: usize,
    diff: String,
    detail: String,
}

#[derive(Debug, Clone, Serialize)]
struct CommonMismatch {
    category: String,
    logical_path: String,
    expected_sha256: String,
    expected_size: usize,
    actual_sha256: String,
    actual_size: usize,
    count: usize,
    source_set_count: usize,
    sample_cases: Vec<String>,
    diff: String,
    detail: String,
}

struct CommonMismatchAggregate {
    case_keys: BTreeSet<String>,
    source_sets: BTreeSet<String>,
    diagnostic: ReportDiagnostic,
}

fn report_diagnostic(diagnostic: &Diagnostic) -> ReportDiagnostic {
    let diff = if diagnostic.detail.starts_with("--- expected") {
        diagnostic.detail.clone()
    } else {
        unified_diff(&diagnostic.expected, &diagnostic.actual)
    };
    ReportDiagnostic {
        category: diagnostic.category.clone(),
        logical_path: diagnostic.logical_path.clone(),
        first_expected_line: diagnostic.first_expected_line,
        expected_sha256: sha256_hex(diagnostic.expected.as_bytes()),
        expected_size: diagnostic.expected.len(),
        actual_sha256: sha256_hex(diagnostic.actual.as_bytes()),
        actual_size: diagnostic.actual.len(),
        diff: cap_text(&diff),
        detail: cap_text(&diagnostic.detail),
    }
}

/// The identity of a mismatch across cases: what differed and the two
/// contents, hashed.  Computed without rendering a diff.
fn mismatch_key(diagnostic: &Diagnostic) -> MismatchKey {
    MismatchKey {
        category: diagnostic.category.clone(),
        logical_path: diagnostic.logical_path.clone(),
        expected_sha256: sha256_hex(diagnostic.expected.as_bytes()),
        actual_sha256: sha256_hex(diagnostic.actual.as_bytes()),
    }
}

fn report_case_value(result: &CaseResult) -> Value {
    serde_json::json!({
        "profile": result.profile,
        "source_set": result.source_set,
        "case_id": result.case_id,
        "html_status": result.html_status,
        "exception_type": result.exception_type,
        "needs_status": result.needs_status,
        "outcome": result.outcome.name(),
        "allowed_by": match &result.outcome {
            CaseOutcome::Allowed(rows) => rows.as_slice(),
            _ => &[],
        },
        "failed_checks": match &result.outcome {
            CaseOutcome::Failed(checks) => checks.as_slice(),
            _ => &[],
        },
        "run_dir": result.run_dir,
        "rerun_filter": result.rerun_filter,
        "common_mismatch_count": result.common_mismatch_count,
        "diagnostics": result.diagnostics.iter().map(report_diagnostic).collect::<Vec<_>>(),
    })
}

fn common_mismatches(results: &[CaseResult]) -> (Vec<CommonMismatch>, BTreeSet<MismatchKey>) {
    let mut grouped = BTreeMap::<MismatchKey, CommonMismatchAggregate>::new();
    for result in results {
        let case_key = format!(
            "{}/{}/{}",
            result.profile, result.source_set, result.case_id
        );
        for diagnostic in &result.diagnostics {
            let entry = grouped.entry(mismatch_key(diagnostic)).or_insert_with(|| {
                CommonMismatchAggregate {
                    case_keys: BTreeSet::new(),
                    source_sets: BTreeSet::new(),
                    diagnostic: report_diagnostic(diagnostic),
                }
            });
            entry.case_keys.insert(case_key.clone());
            entry.source_sets.insert(result.source_set.clone());
        }
    }
    let mut common = Vec::new();
    let mut common_keys = BTreeSet::new();
    for (key, aggregate) in grouped {
        if aggregate.case_keys.len() < 2 {
            continue;
        }
        common_keys.insert(key.clone());
        let sample_cases = aggregate.case_keys.iter().take(3).cloned().collect();
        common.push(CommonMismatch {
            category: key.category,
            logical_path: key.logical_path,
            expected_sha256: key.expected_sha256,
            expected_size: aggregate.diagnostic.expected_size,
            actual_sha256: key.actual_sha256,
            actual_size: aggregate.diagnostic.actual_size,
            count: aggregate.case_keys.len(),
            source_set_count: aggregate.source_sets.len(),
            sample_cases,
            diff: aggregate.diagnostic.diff,
            detail: aggregate.diagnostic.detail,
        });
    }
    common.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.category.cmp(&right.category))
            .then_with(|| left.logical_path.cmp(&right.logical_path))
            .then_with(|| left.expected_sha256.cmp(&right.expected_sha256))
            .then_with(|| left.actual_sha256.cmp(&right.actual_sha256))
    });
    (common, common_keys)
}

/// The parts of a build `html_oracle_aux_gate` holds to the oracle, none of
/// them written by the HTML writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AuxComponent {
    /// The `-w` warning stream.
    Warnings,
    /// The build's exit status, and any failure to run the build at all.
    ExitClass,
    /// `objects.inv`.
    ObjectsInv,
    /// `searchindex.js`.
    SearchIndex,
}

/// The auxiliary component a harness diagnostic belongs to, or `None` for
/// any other output (pages, `genindex.html`, `search.html`, `_static`,
/// `_sources`, `_images`, `.buildinfo`).
///
/// A difference of the exit status and the process failures (`timeout`,
/// `spawn`, `io`, `process`), which carry no logical path, are `ExitClass`, so
/// a case that hangs or fails to spawn can never pass silently.
pub fn aux_component_of(diagnostic: &Diagnostic) -> Option<AuxComponent> {
    match (
        diagnostic.category.as_str(),
        diagnostic.logical_path.as_str(),
    ) {
        ("status" | "timeout" | "spawn" | "io" | "process", "") => Some(AuxComponent::ExitClass),
        (_, "warnings") => Some(AuxComponent::Warnings),
        (_, "objects.inv") => Some(AuxComponent::ObjectsInv),
        (_, "searchindex.js") => Some(AuxComponent::SearchIndex),
        _ => None,
    }
}

/// The parts of a case's output tree `html_oracle_page_gate` holds to
/// the oracle: every output path `aux_component_of` does not claim (C9). The
/// order is the page table's row order within a case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PageComponent {
    /// The body element of a document page.
    Body,
    /// The rest of a document page.
    Chrome,
    /// `genindex.html`, `search.html` and `py-modindex.html`.
    IndexPages,
    /// `_static/`.
    Static,
    /// `_sources/`.
    Sources,
    /// `_images/` and `_downloads/`.
    Media,
    /// Every path no other component claims.
    Other,
}

impl PageComponent {
    const ALL: [PageComponent; 7] = [
        Self::Body,
        Self::Chrome,
        Self::IndexPages,
        Self::Static,
        Self::Sources,
        Self::Media,
        Self::Other,
    ];

    /// The name the page table spells the component with.
    pub fn name(self) -> &'static str {
        match self {
            Self::Body => "Body",
            Self::Chrome => "Chrome",
            Self::IndexPages => "IndexPages",
            Self::Static => "Static",
            Self::Sources => "Sources",
            Self::Media => "Media",
            Self::Other => "Other",
        }
    }

    /// The component `name` spells, exactly as [`Self::name`] does.
    pub fn parse(name: &str) -> Option<PageComponent> {
        Self::ALL
            .into_iter()
            .find(|component| component.name() == name)
    }
}

/// The pages Sphinx writes besides the document pages: the general index,
/// the search page and the Python module index.
pub const INDEX_PAGE_PATHS: [&str; 3] = ["genindex.html", "search.html", "py-modindex.html"];

/// Whether an output path is a document page: a `.html` path outside
/// `_static/`, `_sources/`, `_images/`, `_downloads/` and `_templates/` that
/// is no index page ([`INDEX_PAGE_PATHS`]).
pub fn is_document_page(logical_path: &str) -> bool {
    logical_path.ends_with(".html")
        && ![
            "_static/",
            "_sources/",
            "_images/",
            "_downloads/",
            "_templates/",
        ]
        .iter()
        .any(|prefix| logical_path.starts_with(prefix))
        && !INDEX_PAGE_PATHS.contains(&logical_path)
}

/// The page components a harness diagnostic belongs to: none for one
/// [`aux_component_of`] claims, so every output path belongs to exactly one
/// gate. A document page's `html-body` difference is `Body`, its
/// `html-chrome` difference `Chrome`, and any other (both regions, a
/// fallback or unstructured split, a missing or unexpected page, a text
/// difference) both; a path under `_templates/`, M1's copy of the project's
/// templates, is `Other`.
///
/// Three limits no oracle case has: a `.html` file `html_extra_path` writes
/// at the root and the pages of a split general index count as document
/// pages, and a document under a `_templates/` directory counts as `Other`.
pub fn page_component_of(diagnostic: &Diagnostic) -> &'static [PageComponent] {
    use PageComponent::*;
    let path = diagnostic.logical_path.as_str();
    if aux_component_of(diagnostic).is_some() {
        &[]
    } else if path.starts_with("_static/") {
        &[Static]
    } else if path.starts_with("_sources/") {
        &[Sources]
    } else if path.starts_with("_images/") || path.starts_with("_downloads/") {
        &[Media]
    } else if INDEX_PAGE_PATHS.contains(&path) {
        &[IndexPages]
    } else if path.starts_with("_templates/") {
        &[Other]
    } else if is_document_page(path) {
        match diagnostic.category.as_str() {
            "html-body" => &[Body],
            "html-chrome" => &[Chrome],
            _ => &[Body, Chrome],
        }
    } else {
        &[Other]
    }
}

fn file_kind(diagnostic: &Diagnostic) -> Option<&'static str> {
    let path = diagnostic.logical_path.as_str();
    if diagnostic.category.starts_with("warning") || path == "warnings" {
        Some("warnings")
    } else if path.ends_with("needs.json") {
        Some("needs.json")
    } else if path == "searchindex.js" {
        Some("searchindex")
    } else if path == "objects.inv" {
        Some("objects.inv")
    } else if path.ends_with(".buildinfo") {
        Some("buildinfo")
    } else if path.starts_with("_static/") {
        Some("static")
    } else if path.starts_with("_sources/") {
        Some("sources")
    } else if path.starts_with("_images/") {
        Some("images")
    } else if path.starts_with("_downloads/") {
        Some("downloads")
    } else if path.ends_with(".html") {
        Some("html")
    } else if !path.is_empty() {
        // The root files of `html_extra_path`, and any other output file.
        Some("other")
    } else {
        None
    }
}

fn failing_cases_by_file_kind(results: &[CaseResult]) -> BTreeMap<String, usize> {
    let kinds = [
        "html",
        "searchindex",
        "objects.inv",
        "buildinfo",
        "static",
        "sources",
        "warnings",
        "needs.json",
        "images",
        "downloads",
        "other",
    ];
    let mut counts = kinds
        .into_iter()
        .map(|kind| (kind.to_string(), 0usize))
        .collect::<BTreeMap<_, _>>();
    let failed = |result: &&CaseResult| matches!(result.outcome, CaseOutcome::Failed(_));
    for result in results.iter().filter(failed) {
        let mut seen = BTreeSet::new();
        for diagnostic in &result.diagnostics {
            if let Some(kind) = file_kind(diagnostic) {
                seen.insert(kind);
            }
        }
        for kind in seen {
            *counts.get_mut(kind).expect("file kind is initialized") += 1;
        }
    }
    counts
}

/// Everything a report is built from.  Tests fill the fields they exercise
/// and take the rest from `Default`.
#[derive(Debug, Clone, Copy)]
pub struct ReportInputs<'a> {
    pub total_cases: usize,
    pub excluded_cases: usize,
    pub reference_crash_cases: usize,
    pub results: &'a [CaseResult],
    pub reference_platforms: &'a BTreeMap<String, String>,
    pub reference_cases: &'a [ReferenceCase],
    pub ultra_bin: Option<&'a str>,
}

static NO_PLATFORMS: BTreeMap<String, String> = BTreeMap::new();

impl Default for ReportInputs<'_> {
    fn default() -> Self {
        Self {
            total_cases: 0,
            excluded_cases: 0,
            reference_crash_cases: 0,
            results: &[],
            reference_platforms: &NO_PLATFORMS,
            reference_cases: &[],
            ultra_bin: None,
        }
    }
}

/// How many cases a run scheduled, and how many of them have each outcome.
#[derive(Debug, Default)]
struct OutcomeCounts {
    scheduled: usize,
    passed: usize,
    allowed: usize,
    failed: usize,
}

impl OutcomeCounts {
    fn add(&mut self, outcome: &CaseOutcome) {
        self.scheduled += 1;
        match outcome {
            CaseOutcome::Passed => self.passed += 1,
            CaseOutcome::Allowed(_) => self.allowed += 1,
            CaseOutcome::Failed(_) => self.failed += 1,
        }
    }
}

pub fn build_report(inputs: &ReportInputs<'_>) -> (Value, String) {
    let ReportInputs {
        total_cases,
        excluded_cases,
        reference_crash_cases,
        results,
        reference_platforms,
        reference_cases,
        ultra_bin,
    } = *inputs;
    let mut results = results.to_vec();
    results.sort_by(case_result_order);

    let mut total = OutcomeCounts::default();
    let mut summary = BTreeMap::<(String, String), OutcomeCounts>::new();
    let mut counts_by_source_set = BTreeMap::<String, OutcomeCounts>::new();
    let mut counts_by_category = BTreeMap::<String, usize>::new();
    let mut all_diagnostics = Vec::new();
    for result in &results {
        total.add(&result.outcome);
        summary
            .entry((result.profile.clone(), result.source_set.clone()))
            .or_default()
            .add(&result.outcome);
        counts_by_source_set
            .entry(result.source_set.clone())
            .or_default()
            .add(&result.outcome);
        for diagnostic in &result.diagnostics {
            *counts_by_category
                .entry(diagnostic.category.clone())
                .or_default() += 1;
            all_diagnostics.push(diagnostic.clone());
        }
    }
    all_diagnostics.sort_by(diagnostic_order);
    let first_divergences = group_first_divergences(&all_diagnostics);
    let failing_cases_by_file_kind = failing_cases_by_file_kind(&results);
    let (common_mismatches, common_keys) = common_mismatches(&results);
    for result in &mut results {
        let diagnostics = std::mem::take(&mut result.diagnostics);
        let (common, specific): (Vec<_>, Vec<_>) = diagnostics
            .into_iter()
            .partition(|diagnostic| common_keys.contains(&mismatch_key(diagnostic)));
        result.common_mismatch_count = common.len();
        result.diagnostics = specific;
    }
    let summary_json = summary
        .iter()
        .map(|((profile, source_set), counts)| {
            serde_json::json!({
                "profile": profile,
                "source_set": source_set,
                "scheduled": counts.scheduled,
                "passed": counts.passed,
                "allowed": counts.allowed,
                "failed": counts.failed,
            })
        })
        .collect::<Vec<_>>();
    let source_counts_json = counts_by_source_set
        .iter()
        .map(|(source_set, counts)| {
            (
                source_set.clone(),
                serde_json::json!({
                    "scheduled": counts.scheduled,
                    "passed": counts.passed,
                    "allowed": counts.allowed,
                    "failed": counts.failed,
                }),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let report = serde_json::json!({
        "total_cases": total_cases,
        "scheduled_cases": total.scheduled,
        "passed_cases": total.passed,
        "allowed_cases": total.allowed,
        "failed_cases": total.failed,
        "excluded_cases": excluded_cases,
        "reference_crash_cases": reference_crash_cases,
        "counts_by_source_set": source_counts_json,
        "counts_by_category": counts_by_category,
        "summary_by_profile_source_set": summary_json,
        "categories": counts_by_category,
        "first_divergences": first_divergences,
        "common_mismatches": common_mismatches,
        "failing_cases_by_file_kind": failing_cases_by_file_kind,
        "reference_platforms": reference_platforms,
        "host_platform": std::env::consts::OS,
        "reference_cases": reference_cases,
        "ultra_bin": ultra_bin,
        "cases": results.iter().map(report_case_value).collect::<Vec<_>>(),
    });
    let markdown = render_report_markdown(&report, &results, &first_divergences);
    (report, markdown)
}

pub fn bounded_assertion_message(
    report_markdown: &Path,
    report_json: &Path,
    details: &str,
) -> String {
    let prefix = format!(
        "HTML oracle comparison failed. Complete reports: {} and {}.\n\n",
        report_markdown.display(),
        report_json.display()
    );
    cap_text(&format!("{prefix}{details}"))
}

pub fn apply_retention(run_dir: &Path, passed: bool, keep: Keep) -> Result<(), String> {
    if passed && keep == Keep::Failed && run_dir.exists() {
        fs::remove_dir_all(run_dir)
            .map_err(|error| format!("remove passing run {}: {error}", run_dir.display()))?;
    }
    Ok(())
}

fn case_result_order(left: &CaseResult, right: &CaseResult) -> std::cmp::Ordering {
    left.profile
        .cmp(&right.profile)
        .then_with(|| left.source_set.cmp(&right.source_set))
        .then_with(|| left.case_id.cmp(&right.case_id))
}

fn render_report_markdown(
    report: &Value,
    results: &[CaseResult],
    first_divergences: &[FirstDivergenceGroup],
) -> String {
    let mut output = String::new();
    output.push_str("# HTML Oracle Report\n\n");
    if let Some(ultra_bin) = report["ultra_bin"].as_str() {
        output.push_str(&format!("Ultra binary: `{ultra_bin}`.\n\n"));
    }
    output.push_str("## Summary\n\n");
    output.push_str("| profile | source_set | scheduled | passed | failed |\n");
    output.push_str("| --- | --- | ---: | ---: | ---: |\n");
    for row in report["summary_by_profile_source_set"]
        .as_array()
        .into_iter()
        .flatten()
    {
        output.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            row["profile"].as_str().unwrap_or_default(),
            row["source_set"].as_str().unwrap_or_default(),
            row["scheduled"],
            row["passed"],
            row["failed"],
        ));
    }
    output.push_str(&format!(
        "\nTotal: {} scheduled, {} passed, {} failed; {} excluded, {} reference crashes.\n\n",
        report["scheduled_cases"],
        report["passed_cases"],
        report["failed_cases"],
        report["excluded_cases"],
        report["reference_crash_cases"]
    ));
    let allowed = results
        .iter()
        .filter_map(|result| match &result.outcome {
            CaseOutcome::Allowed(rows) => Some((result, rows)),
            _ => None,
        })
        .collect::<Vec<_>>();
    if !allowed.is_empty() {
        output.push_str(&format!(
            "## Allowed cases\n\nScheduled, neither passed nor failed: {}. Each differs as its \
             rows of the gap tables say, and in nothing else.\n\n| case | rows |\n| --- | --- |\n",
            allowed.len()
        ));
        for (result, rows) in allowed {
            output.push_str(&format!(
                "| {}/{}/{} | {} |\n",
                result.profile,
                result.source_set,
                result.case_id,
                rows.join("; ")
            ));
        }
        output.push('\n');
    }
    if let Some(platforms) = report["reference_platforms"].as_object() {
        if !platforms.is_empty() {
            output.push_str("## Reference platform\n\n");
            output.push_str("| profile | platform |\n| --- | --- |\n");
            for (profile, platform) in platforms {
                output.push_str(&format!(
                    "| {profile} | {} |\n",
                    platform.as_str().unwrap_or_default()
                ));
            }
            if platforms.len() == 1 {
                let platform = platforms
                    .values()
                    .next()
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                output.push_str(&format!("\nReference platform: `{platform}`.\n"));
            }
            let host = report["host_platform"].as_str().unwrap_or_default();
            output.push_str(&format!("\nHost platform: `{host}`.\n"));
            if platforms
                .values()
                .any(|platform| platform.as_str() != Some(host))
            {
                output.push_str(
                    "Separator and path differences are expected when the reference platform differs from the host.\n\n",
                );
            } else {
                output.push('\n');
            }
        }
    }
    if let Some(reference_cases) = report["reference_cases"].as_array() {
        if !reference_cases.is_empty() {
            output.push_str("## Reference-only cases\n\n");
            output.push_str(
                "| profile | source_set | case_id | status | exception_type |\n| --- | --- | --- | --- | --- |\n",
            );
            for case in reference_cases {
                output.push_str(&format!(
                    "| {} | {} | {} | {} | {} |\n",
                    case["profile"].as_str().unwrap_or_default(),
                    case["source_set"].as_str().unwrap_or_default(),
                    case["case_id"].as_str().unwrap_or_default(),
                    case["status"].as_str().unwrap_or_default(),
                    case["exception_type"].as_str().unwrap_or("null"),
                ));
            }
            output.push('\n');
        }
    }
    output.push_str("## Common mismatches\n\n");
    output.push_str(
        "| category | logical path | count | source sets | sample cases |\n| --- | --- | ---: | ---: | --- |\n",
    );
    if let Some(common) = report["common_mismatches"].as_array() {
        for mismatch in common {
            let sample_cases = mismatch["sample_cases"]
                .as_array()
                .map(|cases| {
                    cases
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            output.push_str(&format!(
                "| {} | {} | {} | {} | {sample_cases} |\n",
                mismatch["category"].as_str().unwrap_or_default(),
                mismatch["logical_path"].as_str().unwrap_or_default(),
                mismatch["count"],
                mismatch["source_set_count"],
            ));
        }
    }
    if report["common_mismatches"]
        .as_array()
        .is_none_or(Vec::is_empty)
    {
        output.push_str("| none | | 0 | 0 | |\n");
    }
    output.push('\n');
    output.push_str("## Failing cases by file kind\n\n");
    output.push_str("| file kind | failing cases |\n| --- | ---: |\n");
    if let Some(kinds) = report["failing_cases_by_file_kind"].as_object() {
        for (kind, count) in kinds {
            output.push_str(&format!("| {kind} | {count} |\n"));
        }
    }
    output.push('\n');
    output.push_str("## Category counts\n\n");
    output.push_str("| category | count |\n| --- | ---: |\n");
    if let Some(categories) = report["counts_by_category"].as_object() {
        for (category, count) in categories {
            output.push_str(&format!("| {category} | {count} |\n"));
        }
    }
    output.push_str("\n## Most common first-divergence\n\n");
    output.push_str(
        "| expected line | expected first differing line | actual first differing line | count | sample files |\n| ---: | --- | --- | ---: | --- |\n",
    );
    for group in first_divergences {
        output.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            group
                .expected_line
                .map_or_else(|| "-".to_string(), |line| line.to_string()),
            group.expected_text,
            group.actual_text,
            group.count,
            group.sample_files.join(", ")
        ));
    }
    for result in results {
        let key = format!(
            "{}/{}/{}",
            result.profile, result.source_set, result.case_id
        );
        output.push_str(&format!("\n## {key}\n\n"));
        let status = if matches!(
            result.html_status.as_str(),
            "build-error" | "reference-crash"
        ) {
            format!(
                "{} (exception_type: `{}`)",
                result.html_status,
                result.exception_type.as_deref().unwrap_or("null")
            )
        } else {
            result.html_status.clone()
        };
        output.push_str(&format!(
            "- result: {}\n- status: {status}\n- run directory: {}\n- rerun: HTML_ORACLE_FILTER={} HTML_ORACLE_KEEP=all cargo test --test html_differential html_oracle_exhaustive -- --ignored --nocapture\n",
            result.outcome.name(),
            result.run_dir,
            result.rerun_filter
        ));
        if let CaseOutcome::Failed(checks) = &result.outcome {
            for check in checks {
                output.push_str(&format!("\n```text\n{}\n```\n", cap_text(check)));
            }
        }
        if result.common_mismatch_count > 0 {
            output.push_str(&format!(
                "+{} common mismatches (see Common mismatches)\n",
                result.common_mismatch_count
            ));
        }
        for diagnostic in &result.diagnostics {
            output.push_str(&format!(
                "\n### {} — {}\n\n{}\n",
                diagnostic.category,
                diagnostic.logical_path,
                cap_text(&diagnostic.detail)
            ));
        }
    }
    output
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FirstDivergenceGroup {
    pub expected_line: Option<usize>,
    pub expected_text: String,
    pub actual_text: String,
    pub count: usize,
    pub sample_files: Vec<String>,
}

pub fn group_first_divergences(diagnostics: &[Diagnostic]) -> Vec<FirstDivergenceGroup> {
    let mut grouped = BTreeMap::<(String, String), (usize, BTreeSet<String>, Option<usize>)>::new();
    for diagnostic in diagnostics {
        if diagnostic.category.starts_with("html-") {
            if let Some((computed_line, expected, actual)) =
                first_difference_text(&diagnostic.expected, &diagnostic.actual)
            {
                let expected_line = diagnostic.first_expected_line.unwrap_or(computed_line);
                let (count, sample_files, first_line) =
                    grouped.entry((expected, actual)).or_default();
                *count += 1;
                sample_files.insert(diagnostic.logical_path.clone());
                if first_line.is_none() {
                    *first_line = Some(expected_line);
                }
            }
        }
    }
    let mut groups = grouped
        .into_iter()
        .map(
            |((expected_text, actual_text), (count, sample_files, expected_line))| {
                let sample_files = sample_files.into_iter().take(3).collect();
                FirstDivergenceGroup {
                    expected_line,
                    expected_text,
                    actual_text,
                    count,
                    sample_files,
                }
            },
        )
        .collect::<Vec<_>>();
    groups.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.expected_text.cmp(&right.expected_text))
            .then_with(|| left.actual_text.cmp(&right.actual_text))
    });
    groups.truncate(25);
    groups
}

struct HtmlRegions {
    body: String,
    chrome: String,
    fallback: bool,
}

fn split_html_regions(value: &str) -> Option<HtmlRegions> {
    const MARKER: &str = "<div class=\"body\" role=\"main\">";
    let body_start = value.find(MARKER)?;
    split_element_region(value, body_start, "div", false)
}

/// Splits a reference page as [`diagnose_html`] splits the expected side:
/// `(body element, rest of the page)`, line breaks folded to `\n`; `None`
/// for a page without Sphinx's body element (no fallback split).
pub fn reference_html_regions(page: &str) -> Option<(String, String)> {
    let page = String::from_utf8_lossy(&normalize_crlf(page.as_bytes())).into_owned();
    split_html_regions(&page).map(|regions| (regions.body, regions.chrome))
}

/// The pattern of a `<span>` tag, the start or the end.
const SPAN_TAG: &str = r"(?:<span(?: [^<>]*)?>|</span>)";

/// A page's body element with every highlighted block passed through `rewrite`,
/// which gets the whole block, its outer tags included, and its language
/// ([`language_of_block`]). A page without Sphinx's body element (a missing
/// page, another writer's) is taken whole.
///
/// Two forms are a highlighted block, each written on one side as Pygments'
/// `HtmlFormatter` and Sphinx's writer write it:
///
/// - `<div class="highlight">`, then either one `<pre>` or one
///   `<table class="highlighttable">` with its line-number and its code cell,
///   then the `</div>` right after it (the group `div` is its opening tag);
/// - `<code class="… highlight … highlight-<language>">` up to its `</code>`
///   (the group `code`, and `language` in it).
///
/// Inside a `<pre>`, a line-number cell or the `<code>`, only text and
/// `<span>` tags count: any other tag, or a missing end tag, and the text is
/// no highlighted block. It then stays as it is, so `rewrite` never reaches
/// past the block, and a block one side leaves open is a difference. What
/// stands around a block stays as it is: the `highlight-<language>` wrapper
/// with its classes and attributes, and a caption.
fn rewrite_highlighted_blocks(
    page: &str,
    rewrite: impl Fn(&regex::Captures<'_>, Option<&str>) -> String,
) -> String {
    static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            concat!(
                r#"(?P<div><div class="highlight">)(?:<pre>{tokens}</pre>"#,
                r#"|<table class="highlighttable"><tr>"#,
                r#"<td class="linenos"><div class="linenodiv"><pre>{tokens}</pre></div></td>"#,
                r#"<td class="code"><div><pre>{tokens}</pre></div></td>"#,
                r#"</tr></table>)</div>"#,
                r#"|(?P<code><code class="(?:[^"<>]* )?highlight (?:[^"<>]* )?highlight-(?P<language>[^"<>]*)">)"#,
                r#"{tokens}</code>"#,
            ),
            tokens = format_args!("(?:[^<]|{SPAN_TAG})*")
        ))
        .expect("valid pattern")
    });
    let body = match reference_html_regions(page) {
        Some((body, _)) => body,
        None => String::from_utf8_lossy(&normalize_crlf(page.as_bytes())).into_owned(),
    };
    BLOCK
        .replace_all(&body, |block: &regex::Captures<'_>| {
            rewrite(block, language_of_block(block, &body))
        })
        .into_owned()
}

/// The language Sphinx's writer names for a highlighted block of `body`: an
/// inline literal's last class, or the class before `notranslate` in the tag
/// right before a `<div class="highlight">`. The document's own classes come
/// first there, whatever they are. `None` for a block without such a tag.
fn language_of_block<'a>(block: &regex::Captures<'a>, body: &'a str) -> Option<&'a str> {
    static WRAPPER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^<div class="(?:[^"]* )?highlight-([^" ]+) notranslate"[^<>]*>$"#)
            .expect("valid pattern")
    });
    if let Some(language) = block.name("language") {
        return Some(language.as_str());
    }
    let before = &body[..block.get(0)?.start()];
    let tag = &before[before.rfind('<')?..];
    Some(WRAPPER.captures(tag)?.get(1)?.as_str())
}

/// A page's body with the text between the outer tags of every highlighted
/// block ([`rewrite_highlighted_blocks`]) blanked to `[highlighted]`: what a
/// page whose highlighted code is known to differ must still have right.
pub fn body_outside_highlighting(page: &str) -> String {
    rewrite_highlighted_blocks(page, |block, _language| {
        let (open, close) = match (block.name("div"), block.name("code")) {
            (Some(open), _) => (open, "</div>"),
            (None, Some(open)) => (open, "</code>"),
            (None, None) => unreachable!("one of the two forms matched"),
        };
        format!("{}[highlighted]{close}", open.as_str())
    })
}

/// A page's body with every highlighted block ([`rewrite_highlighted_blocks`])
/// of a language without a lexer stripped of its `<span>` tags: the lines of
/// code, their entities, the line numbers and the tags that hold them stay. A
/// block of a language `has_lexer` holds for, or of none, stays whole. Two
/// bodies equal under it are equal under [`body_outside_highlighting`] too.
pub fn body_with_highlighted_text(page: &str, has_lexer: fn(&str) -> bool) -> String {
    static SPAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(SPAN_TAG).expect("valid pattern"));
    rewrite_highlighted_blocks(page, |block, language| {
        if language.is_none_or(has_lexer) {
            block[0].to_string()
        } else {
            SPAN.replace_all(&block[0], "").into_owned()
        }
    })
}

fn split_actual_html_regions(value: &str) -> Option<HtmlRegions> {
    if let Some(regions) = split_html_regions(value) {
        return Some(regions);
    }
    let candidates = [
        find_opening_tag(value, |tag| {
            tag.contains("role=\"main\"") || tag.contains("role='main'")
        }),
        find_opening_tag(value, |tag| opening_tag_name(tag) == Some("main")),
        find_opening_tag(value, |tag| opening_tag_name(tag) == Some("body")),
    ];
    for candidate in candidates.into_iter().flatten() {
        let (start, tag_name) = candidate;
        if let Some(regions) = split_element_region(value, start, &tag_name, true) {
            return Some(regions);
        }
    }
    None
}

fn find_opening_tag<F>(value: &str, predicate: F) -> Option<(usize, String)>
where
    F: Fn(&str) -> bool,
{
    let mut cursor = 0;
    while let Some(relative_start) = value[cursor..].find('<') {
        let start = cursor + relative_start;
        let end = start + value[start..].find('>')? + 1;
        let tag = &value[start..end];
        if !tag.starts_with("</") && !tag.starts_with("<!") && predicate(tag) {
            return Some((start, opening_tag_name(tag)?.to_string()));
        }
        cursor = end;
    }
    None
}

fn opening_tag_name(tag: &str) -> Option<&str> {
    let tag = tag.strip_prefix('<')?;
    let tag = tag.trim_start();
    if tag.starts_with('/') || tag.starts_with('!') {
        return None;
    }
    let end = tag
        .find(|character: char| {
            character.is_ascii_whitespace() || character == '>' || character == '/'
        })
        .unwrap_or(tag.len());
    Some(&tag[..end])
}

fn split_element_region(
    value: &str,
    body_start: usize,
    tag_name: &str,
    fallback: bool,
) -> Option<HtmlRegions> {
    let mut depth = 0usize;
    let mut cursor = body_start;
    let mut body_end = None;
    while let Some(relative_start) = value[cursor..].find('<') {
        let tag_start = cursor + relative_start;
        let relative_end = value[tag_start..].find('>')?;
        let tag_end = tag_start + relative_end + 1;
        let tag = &value[tag_start..tag_end];
        if tag.starts_with(&format!("</{tag_name}")) {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                body_end = Some(tag_end);
                break;
            }
        } else if opening_tag_name(tag) == Some(tag_name) && !tag.trim_end().ends_with("/>") {
            depth += 1;
        }
        cursor = tag_end;
    }
    let body_end = body_end?;
    Some(HtmlRegions {
        body: value[body_start..body_end].to_string(),
        chrome: format!("{}{}", &value[..body_start], &value[body_end..]),
        fallback,
    })
}

fn first_difference_text(expected: &str, actual: &str) -> Option<(usize, String, String)> {
    let expected = normalize_crlf(expected.as_bytes());
    let actual = normalize_crlf(actual.as_bytes());
    let expected = String::from_utf8_lossy(&expected);
    let actual = String::from_utf8_lossy(&actual);
    first_differing_line(&expected, &actual)
        .map(|(line, expected, actual)| (line, cap_text(expected), cap_text(actual)))
}

fn diagnose_object_keys(
    expected: &serde_json::Map<String, Value>,
    actual: &serde_json::Map<String, Value>,
    category: &str,
    prefix: &str,
) -> Vec<Diagnostic> {
    let mut keys = BTreeSet::new();
    keys.extend(expected.keys().cloned());
    keys.extend(actual.keys().cloned());
    let mut diagnostics = Vec::new();
    for key in keys {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match (expected.get(&key), actual.get(&key)) {
            (Some(expected), None) => diagnostics.push(Diagnostic {
                category: category.to_string(),
                logical_path: path,
                first_expected_line: None,
                expected: json_compact(expected),
                actual: String::new(),
                detail: "key missing from actual output".to_string(),
            }),
            (None, Some(actual)) => diagnostics.push(Diagnostic {
                category: category.to_string(),
                logical_path: path,
                first_expected_line: None,
                expected: String::new(),
                actual: json_compact(actual),
                detail: "extra key in actual output".to_string(),
            }),
            (Some(expected), Some(actual)) if expected != actual => diagnostics.push(Diagnostic {
                category: category.to_string(),
                logical_path: path,
                first_expected_line: None,
                expected: json_compact(expected),
                actual: json_compact(actual),
                detail: "key value differs".to_string(),
            }),
            (Some(_), Some(_)) | (None, None) => {}
        }
    }
    diagnostics
}

fn json_compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "<unserializable>".to_string())
}

/// A parsed record's name, role and priority; a raw record is keyed by its
/// line (no parsed record has an empty role).
fn inventory_identity(record: &InventoryRecord) -> (String, String, i32) {
    match &record.raw {
        Some(line) => (line.clone(), String::new(), 0),
        None => (
            record.name.clone(),
            record.domain_role.clone(),
            record.priority,
        ),
    }
}

fn inventory_record_text(record: &InventoryRecord) -> String {
    match &record.raw {
        Some(line) => line.clone(),
        None => format!(
            "{} {} {} {} {}",
            record.name, record.domain_role, record.priority, record.uri, record.display_name
        ),
    }
}

fn unified_diff(expected: &str, actual: &str) -> String {
    let expected_lines = expected.lines().collect::<Vec<_>>();
    let actual_lines = actual.lines().collect::<Vec<_>>();
    let first = (0..expected_lines.len().max(actual_lines.len()))
        .find(|index| expected_lines.get(*index) != actual_lines.get(*index));
    let Some(first) = first else {
        return String::new();
    };
    let start = first.saturating_sub(3);
    let end = (first + 4).min(expected_lines.len().max(actual_lines.len()));
    let mut output = String::from("--- expected\n+++ actual\n");
    for index in start..end {
        match (expected_lines.get(index), actual_lines.get(index)) {
            (Some(expected), Some(actual)) if expected == actual => {
                output.push_str(&format!(" {expected}\n"));
            }
            (Some(expected), Some(actual)) => {
                output.push_str(&format!("-{expected}\n+{actual}\n"));
            }
            (Some(expected), None) => output.push_str(&format!("-{expected}\n")),
            (None, Some(actual)) => output.push_str(&format!("+{actual}\n")),
            (None, None) => {}
        }
    }
    cap_text(&output)
}

fn cap_text(value: &str) -> String {
    const MAX_DIAGNOSTIC_BYTES: usize = 64 * 1024;
    if value.len() <= MAX_DIAGNOSTIC_BYTES {
        value.to_string()
    } else {
        const MARKER: &[u8] = b"\n[output truncated]\n";
        let prefix_len = MAX_DIAGNOSTIC_BYTES.saturating_sub(MARKER.len());
        let mut capped = value.as_bytes()[..prefix_len].to_vec();
        capped.extend_from_slice(MARKER);
        String::from_utf8_lossy(&capped).into_owned()
    }
}

pub fn case_key(case: &CaseRecord) -> String {
    format!("{}/{}/{}", case.profile, case.source_set, case.case_id)
}

pub fn materialize_case_inputs(
    case: &CaseRecord,
    profile_root: &Path,
    destination: &Path,
) -> Result<(), String> {
    for record in &case.input_files {
        materialize_record(record, profile_root, destination)?;
    }
    Ok(())
}

pub fn materialize_case_expected(
    case: &CaseRecord,
    profile_root: &Path,
    destination: &Path,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut tree = BTreeMap::new();
    for record in &case.files {
        let bytes = read_record(record, profile_root)?;
        write_logical_file(destination, &record.logical_path, &bytes)?;
        tree.insert(record.logical_path.clone(), bytes);
    }
    Ok(tree)
}

pub fn read_record(record: &FileRecord, profile_root: &Path) -> Result<Vec<u8>, String> {
    let path = profile_root.join(native_relative_path(&record.storage_path));
    fs::read(&path).map_err(|error| format!("read {}: {error}", path.display()))
}

pub fn write_logical_file(root: &Path, logical_path: &str, bytes: &[u8]) -> Result<(), String> {
    validate_relative_path(logical_path, "logical_path")?;
    let path = root.join(native_relative_path(logical_path));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    fs::write(&path, bytes).map_err(|error| format!("write {}: {error}", path.display()))
}

pub fn walk_tree(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut tree = BTreeMap::new();
    if !root.exists() {
        return Ok(tree);
    }
    walk_tree_inner(root, root, &mut tree)?;
    Ok(tree)
}

fn walk_tree_inner(
    root: &Path,
    current: &Path,
    tree: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    for entry in
        fs::read_dir(current).map_err(|error| format!("walk {}: {error}", current.display()))?
    {
        let entry = entry.map_err(|error| format!("read directory entry: {error}"))?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("metadata {}: {error}", path.display()))?;
        if metadata.file_type().is_symlink() {
            return Err(format!("symlink in output tree: {}", path.display()));
        }
        if metadata.is_dir() {
            walk_tree_inner(root, &path, tree)?;
        } else if metadata.is_file() {
            let logical_path = path
                .strip_prefix(root)
                .map_err(|error| error.to_string())?
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let bytes =
                fs::read(&path).map_err(|error| format!("read {}: {error}", path.display()))?;
            tree.insert(logical_path, bytes);
        }
    }
    Ok(())
}

pub fn mismatch_diagnostics_with_source_root(
    logical_path: &str,
    expected: &[u8],
    actual: &[u8],
    source_root: Option<&Path>,
) -> Vec<Diagnostic> {
    if compare_file(logical_path, expected, actual, source_root).is_empty() {
        return Vec::new();
    }
    let mut diagnostics = if logical_path.ends_with(".html") {
        let expected = normalize_crlf(expected);
        let actual = replace_source_root_token(&normalize_crlf(actual), source_root, false);
        let actual = replace_escaped_source_root(&actual, source_root);
        match (std::str::from_utf8(&expected), std::str::from_utf8(&actual)) {
            (Ok(expected), Ok(actual)) => vec![diagnose_html(expected, actual)],
            _ => compare_file(
                logical_path,
                expected.as_slice(),
                actual.as_slice(),
                source_root,
            ),
        }
    } else if logical_path == "searchindex.js" {
        let actual = replace_source_root_token(actual, source_root, true);
        match (
            parse_json_value(expected, true),
            parse_json_value(&actual, true),
        ) {
            (Ok(expected), Ok(mut actual)) => {
                normalize_searchindex_source_root(&mut actual, &expected, source_root);
                diagnose_searchindex(&expected, &actual)
            }
            _ => compare_file(logical_path, expected, &actual, source_root),
        }
    } else if logical_path.rsplit('/').next() == Some("needs.json") {
        match (
            parse_json_value(expected, false),
            parse_json_value(actual, false),
        ) {
            (Ok(expected), Ok(actual)) => diagnose_needs_json(&expected, &actual),
            _ => compare_file(logical_path, expected, actual, source_root),
        }
    } else if logical_path == "objects.inv" {
        match (parse_inventory(expected), parse_inventory(actual)) {
            (Ok((expected_header, expected_records)), Ok((actual_header, actual_records)))
                if expected_header == actual_header =>
            {
                let diagnostics = diagnose_inventory(&expected_records, &actual_records);
                if diagnostics.is_empty() {
                    // A difference `diagnose_inventory` cannot show (the
                    // order of the records, or two records it keys alike,
                    // the last kept): the whole inventories'
                    // `objects-inventory-value`.
                    compare_file(logical_path, expected, actual, source_root)
                } else {
                    diagnostics
                }
            }
            _ => compare_file(logical_path, expected, actual, source_root),
        }
    } else {
        compare_file(logical_path, expected, actual, source_root)
    };
    for diagnostic in &mut diagnostics {
        diagnostic.logical_path = logical_path.to_string();
    }
    diagnostics
}

/// The diagnostics of two warning streams: none when they compare equal
/// ([`compare_warnings_with_roots`]), otherwise one per differing line
/// ([`diagnose_warnings`]) — or, for streams that differ only in a final
/// line break, which no line shows, the whole-stream diagnostic.
pub fn warning_diagnostics_with_roots(
    expected: &[u8],
    actual: &[u8],
    expected_roots: Option<WarningRoots<'_>>,
    actual_roots: Option<WarningRoots<'_>>,
) -> Vec<Diagnostic> {
    let whole = compare_warnings_with_roots(expected, actual, expected_roots, actual_roots);
    if whole.is_empty() {
        return whole;
    }
    let lines = diagnose_warnings(
        &normalize_warning_bytes_with_roots(expected, expected_roots),
        &normalize_warning_bytes_with_roots(actual, actual_roots),
    );
    if lines.is_empty() {
        whole
    } else {
        lines
    }
}

/// The line `SphinxCrash::report` ends a crash report with
/// (`src/diagnostics.rs`; `crate::rst::SphinxCrash` re-exports it), after
/// the input's location and `: ` when the crash has one.
pub const CRASH_SENTENCE: &str =
    "Sphinx 9.1.0 crashes on this input; sphinx-ultra stops the build as it does.\n";

/// The stream rule of a reference-crash case: Ultra's normalized
/// stream is the reference's, a line feed, an optional `<location>: ` (one or
/// more characters, none a line feed) and [`CRASH_SENTENCE`].
pub fn reference_crash_stream_matches(reference: &str, actual: &str) -> bool {
    let Some(rest) = actual
        .strip_prefix(reference)
        .and_then(|rest| rest.strip_prefix('\n'))
    else {
        return false;
    };
    let Some(location) = rest.strip_suffix(CRASH_SENTENCE) else {
        return false;
    };
    location.is_empty()
        || location
            .strip_suffix(": ")
            .is_some_and(|location| !location.is_empty() && !location.contains('\n'))
}

/// The `status` diagnostic of an exit code that is not the ledger's.
pub fn exit_code_diagnostic(expected: Option<i32>, actual: Option<i32>) -> Option<Diagnostic> {
    let exit = |code: Option<i32>| {
        code.map(|code| format!("exit {code}"))
            .unwrap_or_else(|| "exit none".to_string())
    };
    (expected != actual).then(|| Diagnostic {
        category: "status".to_string(),
        logical_path: String::new(),
        first_expected_line: None,
        expected: exit(expected),
        actual: exit(actual),
        detail: "exit status differs from the reference's".to_string(),
    })
}

/// The aux diagnostics of a reference-crash case (O4): its exit status must be
/// the ledger's `exit_code` and its normalized `-w` stream must pass
/// [`reference_crash_stream_matches`]. The caller compares the output tree.
/// `reference` is the ledger's `warnings`, already normalized by the
/// generator.
pub fn reference_crash_diagnostics(
    reference: &str,
    expected_exit_code: Option<i32>,
    actual_exit_code: Option<i32>,
    actual_warnings: &[u8],
    actual_roots: Option<WarningRoots<'_>>,
) -> Vec<Diagnostic> {
    let mut diagnostics =
        Vec::from_iter(exit_code_diagnostic(expected_exit_code, actual_exit_code));
    let actual = normalize_warning_bytes_with_roots(actual_warnings, actual_roots);
    if !reference_crash_stream_matches(reference, &actual) {
        let expected = format!("{reference}\n{CRASH_SENTENCE}");
        diagnostics.push(Diagnostic {
            category: "warning-crash-stream".to_string(),
            logical_path: "warnings".to_string(),
            first_expected_line: first_difference_line(&expected, &actual),
            expected,
            actual,
            detail: "the stream is not the reference stream followed by the crash sentence"
                .to_string(),
        });
    }
    diagnostics
}

pub fn needs_builder_diagnostic(
    expected_status: CaseStatus,
    actual_status: CaseStatus,
    actual_tree_empty: bool,
) -> Option<Diagnostic> {
    if expected_status == CaseStatus::Built
        && actual_status == CaseStatus::BuildError
        && actual_tree_empty
    {
        Some(Diagnostic {
            category: "needs-builder".to_string(),
            logical_path: "needs.json".to_string(),
            first_expected_line: None,
            expected: "built".to_string(),
            actual: "build-error".to_string(),
            detail: "Ultra rejected the needs builder before producing output".to_string(),
        })
    } else {
        None
    }
}

fn materialize_record(
    record: &FileRecord,
    profile_root: &Path,
    destination: &Path,
) -> Result<(), String> {
    let bytes = read_record(record, profile_root)?;
    write_logical_file(destination, &record.logical_path, &bytes)
}

fn native_relative_path(value: &str) -> PathBuf {
    value
        .split('/')
        .fold(PathBuf::new(), |mut path, component| {
            path.push(component);
            path
        })
}
