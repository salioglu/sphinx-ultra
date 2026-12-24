//! Python values in a template, the globals Sphinx's environment has, the
//! functions the rewrites call, and the methods of a dict.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use minijinja::value::{from_args, Enumerator, Kwargs, Object, ObjectRepr, Rest, ValueKind};
use minijinja::{AutoEscape, Environment, Error, ErrorKind, State, Value};

use super::{
    failure, jinja2_only, lock, stack_address, LayerFailure, Names, TemplateFailure, COLLECTED,
    IMPORTED_BLOCK_MACRO, JINJA2_ONLY, RENDER_FAILURE,
};
use crate::html::pytext::{markupsafe_escape, PyLiteral};
use crate::html::RENDER_STACK;
use crate::pyformat::float_repr;
use crate::utils::py_repr_str;

/// The value a template sees for a Python value: a dict keeps its insertion
/// order, a tuple prints as one.
pub(crate) fn to_value(literal: &PyLiteral) -> Value {
    match literal {
        PyLiteral::None => Value::from(()),
        PyLiteral::Bool(value) => Value::from(*value),
        PyLiteral::Int(value) => Value::from(*value),
        PyLiteral::BigInt(digits) => big_int(digits),
        PyLiteral::Float(value) => Value::from(*value),
        PyLiteral::Str(text) => Value::from(text.as_str()),
        PyLiteral::List(items) => items.iter().map(to_value).collect(),
        PyLiteral::Tuple(items) => tuple_value(items.iter().map(to_value).collect()),
        PyLiteral::Dict(items) => items
            .iter()
            .map(|(key, value)| (key.as_str(), to_value(value)))
            .collect(),
    }
}

/// An `int` outside `i64`. minijinja holds none outside `i128` and `u128`:
/// such a one is the string of its digits, which prints as the `int` does
/// except inside a container, where it is quoted.
fn big_int(digits: &str) -> Value {
    digits
        .parse::<i128>()
        .map(Value::from)
        .or_else(|_| digits.parse::<u128>().map(Value::from))
        .unwrap_or_else(|_| Value::from(digits))
}

/// A Python tuple.
pub(crate) fn tuple_value(items: Vec<Value>) -> Value {
    Value::from_object(Tuple { items, class: None })
}

/// A class made by `typing.NamedTuple`.
#[derive(Debug)]
pub(crate) struct NamedTuple {
    pub(crate) name: &'static str,
    pub(crate) fields: &'static [&'static str],
}

/// An instance of `class`, an item per field: a tuple whose items have names
/// too.
pub(crate) fn named_tuple_value(class: &'static NamedTuple, items: Vec<Value>) -> Value {
    debug_assert_eq!(items.len(), class.fields.len(), "{}", class.name);
    let class = Some(class);
    Value::from_object(Tuple { items, class })
}

/// A `markupsafe.Markup`: text no escape changes.
pub(crate) fn markup(text: String) -> Value {
    Value::from_safe_string(text)
}

#[derive(Debug)]
struct Tuple {
    items: Vec<Value>,
    class: Option<&'static NamedTuple>,
}

impl Object for Tuple {
    fn repr(self: &Arc<Self>) -> ObjectRepr {
        ObjectRepr::Seq
    }

    fn get_value(self: &Arc<Self>, key: &Value) -> Option<Value> {
        let index = match key.as_str() {
            Some(name) => self.class?.fields.iter().position(|field| *field == name),
            None => key.as_usize(),
        };
        self.items.get(index?).cloned()
    }

    fn enumerate(self: &Arc<Self>) -> Enumerator {
        Enumerator::Seq(self.items.len())
    }

    /// For what minijinja makes a string of itself: `~`, `|upper`.
    fn render(self: &Arc<Self>, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tuple_repr(self))
    }
}

/// `value` with each named tuple in it as a plain one, the form a captured
/// context has them in. A list stays a list.
#[cfg(test)]
pub(crate) fn without_names(value: &Value) -> Value {
    if let Some(tuple) = value.downcast_object_ref::<Tuple>() {
        return tuple_value(tuple.items.iter().map(without_names).collect());
    }
    match value.kind() {
        ValueKind::Seq => {
            let items = value.try_iter().into_iter().flatten();
            items.map(|item| without_names(&item)).collect()
        }
        _ => value.clone(),
    }
}

fn tuple_repr(tuple: &Tuple) -> String {
    let items = &tuple.items;
    if let Some(class) = tuple.class {
        let fields = class.fields.iter().zip(items);
        let fields = fields.map(|(name, item)| format!("{name}={}", py_repr_value(item)));
        return format!("{}({})", class.name, joined(fields));
    }
    match &items[..] {
        [item] => format!("({},)", py_repr_value(item)),
        _ => format!("({})", joined(items.iter().map(py_repr_value))),
    }
}

fn joined(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join(", ")
}

/// Python `str(value)`, the text `{{ value }}` prints.
pub(crate) fn py_str_value(value: &Value) -> String {
    match value.as_str() {
        Some(text) => text.to_string(),
        None if value.is_undefined() => String::new(),
        None => py_repr_value(value),
    }
}

/// Python `repr(value)`. A list the engine computes lazily (`xs[1:]`,
/// `xs + ys`) is a list; the engine's own objects print as it prints them.
fn py_repr_value(value: &Value) -> String {
    if let Some(tuple) = value.downcast_object_ref() {
        return tuple_repr(tuple);
    }
    match value.kind() {
        ValueKind::Undefined => "Undefined".to_string(),
        ValueKind::String => py_repr_str(value.as_str().unwrap_or_default()),
        ValueKind::Number if !value.is_integer() => {
            f64::try_from(value.clone()).map_or_else(|_| value.to_string(), float_repr)
        }
        ValueKind::Seq | ValueKind::Iterable => {
            let items = value.try_iter().into_iter().flatten();
            format!("[{}]", joined(items.map(|item| py_repr_value(&item))))
        }
        ValueKind::Map if is_dict(value) => {
            let entries = dict_items(value)
                .into_iter()
                .map(|(key, value)| format!("{}: {}", py_repr_value(&key), py_repr_value(&value)));
            format!("{{{}}}", joined(entries))
        }
        _ => value.to_string(),
    }
}

/// Whether a value is a Python dict. minijinja makes maps of its own objects
/// too: an imported module, a macro, `loop`, a namespace. Their types are
/// private, but not the names of the types.
pub(super) fn is_dict(value: &Value) -> bool {
    value.kind() == ValueKind::Map
        && value.as_object().is_some_and(|object| {
            let name = object.type_name();
            !name.starts_with("minijinja::vm::") && !name.ends_with("::Namespace")
        })
}

/// Whether a value is the `loop` of a `{% for %}`.
pub(super) fn is_loop(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.type_name() == "minijinja::vm::loop_object::Loop")
}

fn dict_items(dict: &Value) -> Vec<(Value, Value)> {
    dict.as_object()
        .and_then(|object| object.try_iter_pairs())
        .into_iter()
        .flatten()
        .collect()
}

/// The arguments of a call as Python binds them to `parameters`, by position
/// or by name; `None` for a parameter without one.
pub(super) fn bind<const N: usize>(
    args: &[Value],
    parameters: [&str; N],
) -> Result<[Option<Value>; N], Error> {
    let (positional, keywords): (&[Value], Kwargs) = from_args(args)?;
    if positional.len() > N {
        return Err(ErrorKind::TooManyArguments.into());
    }
    let mut bound = std::array::from_fn(|at| positional.get(at).cloned());
    for name in keywords.args() {
        let at = parameters.iter().position(|parameter| *parameter == name);
        match at {
            Some(at) if bound[at].is_none() => bound[at] = Some(keywords.get(name)?),
            _ => return Err(unknown_keyword(name)),
        }
    }
    Ok(bound)
}

/// [`bind`] for a function that needs every argument.
fn bind_all<const N: usize>(args: &[Value], parameters: [&str; N]) -> Result<[Value; N], Error> {
    let bound = bind(args, parameters)?;
    if bound.iter().any(Option::is_none) {
        return Err(ErrorKind::MissingArgument.into());
    }
    Ok(bound.map(Option::unwrap_or_default))
}

fn unknown_keyword(name: &str) -> Error {
    let detail = format!("keyword argument {name}");
    failure(TemplateFailure::LayerOnly, JINJA2_ONLY, detail)
}

/// The functions of Jinja2 3.1.6 that minijinja does not have.
const JINJA2_ONLY_FUNCTIONS: [&str; 3] = ["cycler", "joiner", "lipsum"];

pub(super) fn register(env: &mut Environment<'static>, names: &Arc<Mutex<Names>>) {
    for name in JINJA2_ONLY_FUNCTIONS {
        env.add_function(name, jinja2_only("function", name));
    }
    // `gettext.NullTranslations` (`Lib/gettext.py:283-304`), as Jinja2's
    // i18n extension installs it.
    env.add_function("_", gettext);
    env.add_function("gettext", gettext);
    env.add_function("pgettext", |args: &[Value]| {
        bind_all(args, ["context", "message"]).map(|[_, message]| message)
    });
    env.add_function("ngettext", |args: &[Value]| {
        bind_all(args, ["msgid1", "msgid2", "n"])
            .map(|[singular, plural, count]| plural_form(singular, plural, &count))
    });
    env.add_function("npgettext", |args: &[Value]| {
        bind_all(args, ["context", "msgid1", "msgid2", "n"])
            .map(|[_, singular, plural, count]| plural_form(singular, plural, &count))
    });
    env.add_function("_sphinx_trans", trans);
    env.add_function("_sphinx_ntrans", ntrans);
    env.add_function("_sphinx_include_without_context", include_without_context);
    let names = Arc::clone(names);
    env.add_function(
        "_sphinx_import_guard",
        move |state: &State, template: Value, line: usize, imported: Rest<String>| {
            check_import(state, &template, line, &imported, &names).map(|()| template)
        },
    );
    env.add_function("accesskey", accesskey);
    env.add_function("idgen", || Value::from_object(IdGen::default()));
    env.add_function("warning", warning);
    // Sphinx prints the context with its object addresses. The parameters are
    // those of `pprint.pformat` behind the context.
    env.add_function("debug", |args: &[Value]| {
        let parameters = [
            "indent",
            "width",
            "depth",
            "compact",
            "sort_dicts",
            "underscore_numbers",
        ];
        bind(args, parameters).map(|_| "")
    });
    env.set_unknown_method_callback(dict_method);
}

fn gettext(args: &[Value]) -> Result<Value, Error> {
    bind_all(args, ["message"]).map(|[message]| message)
}

fn plural_form(singular: Value, plural: Value, count: &Value) -> Value {
    if *count == Value::from(1) {
        singular
    } else {
        plural
    }
}

/// What `{% trans %}` became: the message, then its variables as keywords.
fn trans(state: &State, message: &str, variables: Kwargs) -> Result<Value, Error> {
    format_message(state, message, &variables)
}

/// What a `{% trans %}` with a `{% pluralize %}` became.
fn ntrans(
    state: &State,
    singular: &str,
    plural: &str,
    count: Value,
    variables: Kwargs,
) -> Result<Value, Error> {
    let message = if count == Value::from(1) {
        singular
    } else {
        plural
    };
    format_message(state, message, &variables)
}

/// `message % variables`, or the message itself without variables
/// (`jinja2/ext.py`, `_make_node`). In an `{% autoescape true %}` region the
/// message is safe and the variables are escaped into it.
fn format_message(state: &State, message: &str, variables: &Kwargs) -> Result<Value, Error> {
    let escapes = state.auto_escape() != AutoEscape::None;
    let mut text = String::with_capacity(message.len());
    if variables.args().next().is_none() {
        text.push_str(message);
    } else {
        let mut rest = message;
        while let Some(at) = rest.find('%') {
            text.push_str(&rest[..at]);
            rest = &rest[at + 1..];
            if let Some(after) = rest.strip_prefix('%') {
                text.push('%');
                rest = after;
                continue;
            }
            let variable = rest
                .strip_prefix('(')
                .and_then(|rest| rest.split_once(")s"))
                .filter(|(name, _)| variables.has(name));
            let Some((name, after)) = variable else {
                let detail = format!("no format for the % before {}", py_repr_str(rest));
                return Err(failure(TemplateFailure::Shared, RENDER_FAILURE, detail));
            };
            let value: Value = variables.get(name)?;
            let printed = py_str_value(&value);
            if escapes && !value.is_safe() {
                text.push_str(&markupsafe_escape(&printed));
            } else {
                text.push_str(&printed);
            }
            rest = after;
        }
        text.push_str(rest);
    }
    Ok(if escapes {
        markup(text)
    } else {
        Value::from(text)
    })
}

/// How much of the stack a render may have used where an include without
/// context starts. Such an include is a render of its own, in which minijinja
/// counts the depth from 0 to its limit of 500 again, so the depth of all the
/// renders in each other is what the stack measures. The deepest single render
/// (a block that calls itself) needs 6.4 MiB in a debug build and 1.5 MiB in a
/// release build. With these 4 MiB before it the worst case is 10.5 MiB, which
/// leaves 5.5 MiB of [`RENDER_STACK`] to a target with larger frames than those
/// of macOS arm64, where this was measured (10.4 MiB with 300 levels of a block
/// before the include, 4.0 MiB in a release build).
pub(crate) const INCLUDE_STACK_LIMIT: usize = RENDER_STACK / 4;

/// What `{% include … without context %}` became: the named template, or the
/// first of a list that exists, rendered with an empty context.
fn include_without_context(state: &State, names: Value, options: Kwargs) -> Result<Value, Error> {
    let ignore_missing = options
        .get::<Option<bool>>("ignore_missing")?
        .unwrap_or(false);
    options.assert_all_used()?;
    let candidates = match names.kind() {
        ValueKind::Undefined => return Err(ErrorKind::UndefinedError.into()),
        ValueKind::Seq | ValueKind::Iterable => names.try_iter()?.collect(),
        _ => vec![names.clone()],
    };
    for candidate in candidates {
        let Some(name) = candidate.as_str() else {
            let detail = format!("template name {}", py_repr_value(&candidate));
            return Err(failure(TemplateFailure::Shared, RENDER_FAILURE, detail));
        };
        let template = match state.get_template(name) {
            Ok(template) => template,
            Err(error) if error.kind() == ErrorKind::TemplateNotFound => continue,
            Err(error) => return Err(error),
        };
        let start = COLLECTED.with_borrow(|collected| collected.stack_start);
        if start.is_some_and(|start| start.abs_diff(stack_address()) > INCLUDE_STACK_LIMIT) {
            let detail = "too many includes in each other";
            return Err(failure(TemplateFailure::Shared, RENDER_FAILURE, detail));
        }
        // The included text is output, not a value to escape.
        return template.render(()).map(markup);
    }
    if ignore_missing {
        return Ok(Value::from(""));
    }
    let detail = format!("template {} does not exist", py_repr_value(&names));
    Err(Error::new(ErrorKind::TemplateNotFound, detail))
}

/// The guard around the template of an import tag, at `line`. `imported` are
/// the names of a `{% from %}`: one that is a macro sphinx-ultra made a block
/// of ends the render. Without names the whole template is imported, and its
/// lack of those macros is a notice. What the tag itself fails on is left to
/// it.
fn check_import(
    state: &State,
    template: &Value,
    line: usize,
    imported: &[String],
    names: &Mutex<Names>,
) -> Result<(), Error> {
    // Jinja2 fails on a list, of which minijinja imports the first it finds.
    let Some(name) = template.as_str() else {
        return Ok(());
    };
    // This loads the template, and notes its macros.
    if state.get_template(name).is_err() {
        return Ok(());
    }
    let mut macros = lock(names).exported.get(name).cloned().unwrap_or_default();
    if !imported.is_empty() {
        macros.retain(|name| imported.contains(name));
    }
    if macros.is_empty() {
        return Ok(());
    }
    let (macros, template) = (macros.join(", "), py_repr_str(name));
    if !imported.is_empty() {
        return Err(LayerFailure {
            kind: TemplateFailure::LayerOnly,
            construct: IMPORTED_BLOCK_MACRO,
            detail: format!("macro {macros} of {template}"),
            // The engine has the last line of the call.
            at: Some((state.name().to_string(), Some(line))),
        }
        .into());
    }
    let notice = format!(
        "template {}, line {line}: import of a template with block-holding macros: {template} \
         defines {macros}, which the imported name does not have in sphinx-ultra",
        py_repr_str(state.name())
    );
    COLLECTED.with_borrow_mut(|collected| {
        if !collected.notices.contains(&notice) {
            collected.notices.push(notice);
        }
    });
    Ok(())
}

#[derive(Debug, Default)]
struct AccessKeys(Mutex<BTreeSet<String>>);

impl Object for AccessKeys {}

/// `accesskey` (`sphinx/jinja2glue.py:86-93`): the attribute, the first time
/// the key is used. The used keys belong to the render: a template shares them
/// with those it includes and imports, where Jinja2 gives each its own.
fn accesskey(state: &State, args: &[Value]) -> Result<String, Error> {
    let [key] = bind_all(args, ["key"])?;
    let used = state.get_or_set_temp_object("_accesskeys", AccessKeys::default);
    let text = py_str_value(&key);
    let mut used = used.0.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(if key.is_true() && used.insert(text.clone()) {
        format!("accesskey=\"{text}\"")
    } else {
        String::new()
    })
}

/// `idgen` (`sphinx/jinja2glue.py:96-107`).
#[derive(Debug, Default)]
struct IdGen(AtomicU64);

impl Object for IdGen {
    fn repr(self: &Arc<Self>) -> ObjectRepr {
        ObjectRepr::Plain
    }

    fn call_method(
        self: &Arc<Self>,
        _state: &State<'_, '_>,
        method: &str,
        args: &[Value],
    ) -> Result<Value, Error> {
        let id = match method {
            "current" => self.0.load(Ordering::Relaxed),
            "next" => self.0.fetch_add(1, Ordering::Relaxed) + 1,
            _ => return Err(ErrorKind::UnknownMethod.into()),
        };
        from_args::<()>(args)?;
        Ok(Value::from(id))
    }
}

const WARNING_WITH_ARGUMENTS: &str = "warning() with arguments";

/// `warning` (`sphinx/jinja2glue.py:110-117`); it prints nothing. Every
/// argument but the message is one for the logger.
fn warning(state: &State, args: &[Value]) -> Result<&'static str, Error> {
    let (positional, keywords): (&[Value], Kwargs) = from_args(args)?;
    let message = match positional.first() {
        Some(message) => message.clone(),
        None => keywords.get("message")?,
    };
    let message = py_str_value(&message);
    if positional.len() + keywords.args().count() > 1 {
        return Err(failure(
            TemplateFailure::LayerOnly,
            WARNING_WITH_ARGUMENTS,
            message,
        ));
    }
    let message = match state.lookup("pagename") {
        Some(page) => {
            let suffix = state.lookup("file_suffix").unwrap_or_default();
            let (page, suffix) = (py_str_value(&page), py_str_value(&suffix));
            format!("in rendering {page}{suffix}: {message}")
        }
        None => message,
    };
    COLLECTED.with_borrow_mut(|collected| collected.warnings.push(message));
    Ok("")
}

/// The methods of a dict that templates call; every other method is unknown.
fn dict_method(_state: &State, value: &Value, name: &str, args: &[Value]) -> Result<Value, Error> {
    if !is_dict(value) || !["items", "keys", "values", "get"].contains(&name) {
        return Err(ErrorKind::UnknownMethod.into());
    }
    if name == "get" {
        // `dict.get` takes no keywords.
        let (args, keywords): (&[Value], Kwargs) = from_args(args)?;
        if let Some(name) = keywords.args().next() {
            return Err(unknown_keyword(name));
        }
        let (key, default) = match args {
            [key] => (key, Value::from(())),
            [key, default] => (key, default.clone()),
            [] => return Err(ErrorKind::MissingArgument.into()),
            _ => return Err(ErrorKind::TooManyArguments.into()),
        };
        let found = value.get_item(key)?;
        return Ok(if found.is_undefined() { default } else { found });
    }
    from_args::<()>(args)?;
    let items = dict_items(value).into_iter();
    Ok(match name {
        "keys" => items.map(|(key, _)| key).collect(),
        "values" => items.map(|(_, value)| value).collect(),
        _ => items
            .map(|(key, value)| tuple_value(vec![key, value]))
            .collect(),
    })
}
