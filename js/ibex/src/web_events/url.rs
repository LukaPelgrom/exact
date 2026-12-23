//! Keep the URL serialization and the live URLSearchParams in the same realm.
//! Ibex replaces a params object's private record on every successful edit.
//! Its identity tells us exactly when to apply form encoding, even for a sort
//! that leaves the order unchanged.

use super::{
    alloc_accessor_pair, alloc_external_native_fn, host_record, install_class_with_proto, oom,
    put_own_prop_with_attrs, set_host_slot, PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_ENUMERABLE,
};
use crate::host::borrow_vm_str;
use ibex_heap::{ElementsKind, OutOfMemory};
use ibex_value::{HeapPtr32, Value};
use ibex_vm::coerce::to_string_val;
use ibex_vm::collections::map_get;
use ibex_vm::object::{
    alloc_array, alloc_object_with_proto, array_get, array_push, array_set, get_prop_by_atom,
};
use ibex_vm::{register_external_native, Vm};
use std::borrow::Cow;
use url::{quirks, Position::*, Url};

const CTOR: u16 = 0;

// The first three slots hold the brand, the params object and the pair record
// used for href. A getter's id is also its cache slot in the URL record.
const KIND_URL: i32 = 4;
const PARAMS: u16 = 1;
const PAIRS: usize = 2;
const HREF: u16 = 3;
const ORIGIN: u16 = 4;
const PROTOCOL: u16 = 5;
const USERNAME: u16 = 6;
const PASSWORD: u16 = 7;
const HOST: u16 = 8;
const HOSTNAME: u16 = 9;
const PORT: u16 = 10;
const PATHNAME: u16 = 11;
const SEARCH: u16 = 12;
const HASH: u16 = 13;
const CAN_PARSE: u16 = 14;
const SET: u16 = 16;

// The VM traces these intrinsics across collections and template resets.
// Never consult guest properties to construct or serialize the pair list.
const PROTOTYPE: usize = 0;
const PARAMS_CTOR: usize = 1;
const SERIALIZE: usize = 2;

pub(crate) fn install(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let module = register_external_native(vm, dispatch);
    let proto = install_class_with_proto(
        vm,
        module,
        "URL",
        vm.roots.intrinsics.object_proto,
        CTOR,
        &[("toString", HREF), ("toJSON", HREF)],
        &[("origin", ORIGIN), ("searchParams", PARAMS)],
        &[("canParse", CAN_PARSE)],
    )?;
    vm.set_web_slot(PROTOTYPE, Value::from_object(proto));
    for (name, field) in [
        ("href", HREF),
        ("protocol", PROTOCOL),
        ("username", USERNAME),
        ("password", PASSWORD),
        ("host", HOST),
        ("hostname", HOSTNAME),
        ("port", PORT),
        ("pathname", PATHNAME),
        ("search", SEARCH),
        ("hash", HASH),
    ] {
        let mut scope = vm.root_scope();
        let vm = scope.vm();
        let get = alloc_external_native_fn(vm, &format!("get {name}"), module, field)?;
        let get = vm.push_root(Value::from_object(get));
        let set = alloc_external_native_fn(vm, &format!("set {name}"), module, SET | field)?;
        let pair = alloc_accessor_pair(vm, vm.root_at(get), Value::from_object(set))?;
        let key = vm.roots.atoms.intern(name);
        let proto = vm.web_slot(PROTOTYPE).as_ptr().unwrap();
        let attrs = PROP_ACCESSOR | PROP_ENUMERABLE | PROP_CONFIGURABLE;
        put_own_prop_with_attrs(vm, proto, key, pair, attrs)?;
    }
    let ctor = vm.get_global("URLSearchParams");
    vm.set_web_slot(PARAMS_CTOR, ctor);
    let proto = get_prop_by_atom(vm, ctor, vm.wk.prototype);
    let key = vm.roots.atoms.intern("toString");
    let serialize = get_prop_by_atom(vm, proto, key);
    vm.set_web_slot(SERIALIZE, serialize);
    Ok(())
}

fn record(vm: &mut Vm, this: usize) -> Result<HeapPtr32, Value> {
    host_record(vm, this, &[KIND_URL], "URL")
}

fn charge(vm: &mut Vm, bytes: usize) -> Result<(), Value> {
    vm.charge_runtime_fuel((bytes / 64).max(1) as u64)
        .map_err(|_| Value::UNDEFINED)
}

// Keep the VM's combined URL input limit and its terminal memory fault.
fn input(vm: &mut Vm, value: Value, prior_bytes: usize) -> Result<String, Value> {
    let text = to_string_val(vm, value)?;
    charge(vm, text.len())?;
    if prior_bytes.saturating_add(text.len()) > vm.heap.max_heap_bytes / 4 {
        vm.state.status = ibex_vm::abi::DISPATCH_OOM;
        return Err(Value::UNDEFINED);
    }
    Ok(text)
}

fn string(vm: &mut Vm, text: &str) -> Result<Value, Value> {
    vm.alloc_str(text)
        .map(Value::from_string)
        .map_err(|_| oom(vm))
}

fn pairs(vm: &mut Vm, params: Value) -> Result<Value, Value> {
    map_get(vm, vm.roots.host_slots, params)
        .ok_or_else(|| vm.make_type_error("Invalid URLSearchParams"))
}

// The VM checks the pair limit as it parses. Finish that check before
// changing either view, including a params object saved by the caller.
fn parse_params(vm: &mut Vm, url: &Url) -> Result<usize, Value> {
    let query = string(vm, quirks::search(url))?;
    let fresh = vm.call_value(vm.web_slot(PARAMS_CTOR), Value::UNDEFINED, &[query])?;
    Ok(vm.push_root(fresh))
}

// A plain ASCII domain can contain an xn-- label which the IDNA decoder
// rejects. Validate the rest of the authority with the same parser, keeping
// the original domain for serialization and every component read.
struct Parsed {
    url: Url,
    ascii: Option<String>,
}

fn ascii_domain(host: &str) -> Option<String> {
    let host = host.split([':', '/', '?', '#', '\\']).next()?;
    if !host
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return None;
    }
    let lower = host.to_ascii_lowercase();
    lower
        .split('.')
        .any(|s| s.starts_with("xn--"))
        .then_some(lower)
}

fn tuple(url: &Url) -> bool {
    matches!(url.scheme(), "ftp" | "http" | "https" | "ws" | "wss")
}

impl Parsed {
    fn parse(input: &str, base: Option<&Self>) -> Result<Self, url::ParseError> {
        // A network-path reference on a special base consumes all initial
        // slashes and backslashes, just like an absolute URL.
        let text = input.trim_matches(|c: char| c <= ' ');
        let absolute;
        let input = match base {
            Some(base)
                if tuple(&base.url)
                    && text.starts_with(['/', '\\'])
                    && text[1..].starts_with(['/', '\\']) =>
            {
                absolute = format!("{}{text}", quirks::protocol(&base.url));
                absolute.as_str()
            }
            _ => input,
        };
        let parser = || Url::options().base_url(base.map(|b| &b.url));
        let mut ascii = None;
        let mut url = match parser().parse(input) {
            Err(url::ParseError::IdnaError) => {
                let (scheme, rest) = input.split_once("//").ok_or(url::ParseError::IdnaError)?;
                let authority = rest.split(['/', '?', '#', '\\']).next().unwrap();
                let host = authority.rsplit('@').next().unwrap();
                let name = ascii_domain(host).ok_or(url::ParseError::IdnaError)?;
                let start = scheme.len() + 2 + authority.len() - host.len();
                let mut escaped = input.to_owned();
                escaped.replace_range(start..start + name.len(), &name.replace("xn--", "xn__"));
                let url = parser().parse(&escaped)?;
                ascii = Some(name);
                url
            }
            result => result?,
        };
        // Encode the last space before a query or fragment before either
        // can be removed, or the parser would strip it on the next write.
        if url.cannot_be_a_base() {
            if let Some(path) = url.path().strip_suffix(' ') {
                url.set_path(&format!("{path}%20"));
            }
        }
        if let Some(base) = base {
            let path = text
                .split_once(':')
                .filter(|(s, _)| s.eq_ignore_ascii_case("file"))
                .map_or(text, |(_, path)| path);
            let authority = path.starts_with(['/', '\\']) && path[1..].starts_with(['/', '\\']);
            if url.scheme() == "file"
                && base.url.scheme() == "file"
                && !authority
                && base.url.has_host()
                && !url.has_host()
            {
                url.set_host(base.url.host_str())?;
            }
            if ascii.is_none()
                && base.ascii.is_some()
                && !authority
                && url.host_str() == base.url.host_str()
                && Url::parse(text).is_err()
            {
                ascii = base.ascii.clone();
            }
        }
        Ok(Self { url, ascii })
    }

    fn hostname(&self) -> &str {
        self.ascii
            .as_deref()
            .unwrap_or_else(|| quirks::hostname(&self.url))
    }

    fn host(&self) -> Cow<'_, str> {
        match &self.ascii {
            Some(name) => Cow::Owned(format!("{name}{}", &self.url[AfterHost..AfterPort])),
            None => Cow::Borrowed(quirks::host(&self.url)),
        }
    }

    fn href(&self) -> Cow<'_, str> {
        let url = &self.url;
        if let Some(name) = &self.ascii {
            return Cow::Owned(format!("{}{name}{}", &url[..BeforeHost], &url[AfterHost..]));
        }
        // A path starting with // needs a /. guard only without an authority.
        if !url.has_host() && !url[..BeforePath].ends_with("//") && !url.cannot_be_a_base() {
            let guard = if url.path().starts_with("//") {
                "/."
            } else {
                ""
            };
            return Cow::Owned(format!(
                "{}{guard}{}",
                quirks::protocol(url),
                &url[BeforePath..]
            ));
        }
        Cow::Borrowed(url.as_str())
    }

    fn origin(&self) -> String {
        if tuple(&self.url) {
            return format!("{}//{}", quirks::protocol(&self.url), self.host());
        }
        if self.url.scheme() == "blob" {
            if let Ok(inner) = Url::parse(self.url.path()) {
                if matches!(inner.scheme(), "http" | "https") {
                    return format!("{}//{}", quirks::protocol(&inner), quirks::host(&inner));
                }
            }
        }
        "null".into()
    }

    fn assign(&mut self, field: u16, text: &str) {
        let url = &mut self.url;
        // Invalid component writes leave the URL unchanged. Only href can throw.
        let _ = match field {
            PROTOCOL
                if text.split(':').next().unwrap().eq_ignore_ascii_case("file")
                    && tuple(url)
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.port().is_none() =>
            {
                if let Ok(file) = Url::parse(&format!("file{}", &url[AfterScheme..])) {
                    *url = file;
                }
                return;
            }
            PROTOCOL => quirks::set_protocol(url, text),
            USERNAME => quirks::set_username(url, text),
            PASSWORD => quirks::set_password(url, text),
            HOST | HOSTNAME => {
                let set = if field == HOST {
                    quirks::set_host
                } else {
                    quirks::set_hostname
                };
                if set(url, text).is_ok() {
                    self.ascii = None;
                } else if let Some(name) = ascii_domain(text) {
                    let escaped =
                        format!("{}{}", name.replace("xn--", "xn__"), &text[name.len()..]);
                    if set(url, &escaped).is_ok() {
                        self.ascii = Some(name);
                    }
                }
                return;
            }
            PORT if !text.is_empty() && text.trim_matches(['\n', '\t', '\r']).is_empty() => return,
            PORT => quirks::set_port(url, text),
            PATHNAME => Ok(quirks::set_pathname(url, text)),
            SEARCH => Ok(quirks::set_search(url, text)),
            HASH => Ok(quirks::set_hash(url, text)),
            _ => unreachable!(),
        };
    }
}

fn store(
    vm: &mut Vm,
    this: usize,
    parsed: &Parsed,
    params: usize,
    source: usize,
    exposed: bool,
) -> Result<(), Value> {
    let list = pairs(vm, vm.root_at(source))?;
    let list = vm.push_root(list);
    let record =
        alloc_array(vm, HASH as usize + 1, ElementsKind::PackedValues).map_err(|_| oom(vm))?;
    let record = vm.push_root(Value::from_object(record));
    let push = |vm: &mut Vm, value| {
        array_push(vm, vm.root_at(record).as_ptr().unwrap(), value).map_err(|_| oom(vm))
    };
    push(vm, Value::from_i32(KIND_URL))?;
    push(vm, vm.root_at(params))?;
    push(
        vm,
        if exposed {
            vm.root_at(list)
        } else {
            Value::UNDEFINED
        },
    )?;
    let url = &parsed.url;
    for text in [
        parsed.href().as_ref(),
        &parsed.origin(),
        quirks::protocol(url),
        quirks::username(url),
        quirks::password(url),
        parsed.host().as_ref(),
        parsed.hostname(),
        quirks::port(url),
        quirks::pathname(url),
        quirks::search(url),
        quirks::hash(url),
    ] {
        let value = string(vm, text)?;
        push(vm, value)?;
    }
    if params != source {
        set_host_slot(vm, vm.root_at(params), vm.root_at(list)).map_err(|_| oom(vm))?;
    }
    set_host_slot(vm, vm.root_at(this), vm.root_at(record)).map_err(|_| oom(vm))
}

fn construct(vm: &mut Vm, args: &[Value], op: u16) -> Result<Value, Value> {
    if args.is_empty() {
        return Err(vm.make_type_error("URL requires an input"));
    }
    let base = vm.push_root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let text = input(vm, args[0], 0)?;
    let base = (!vm.root_at(base).is_undefined())
        .then(|| input(vm, vm.root_at(base), text.len()))
        .transpose()?;
    let parsed = base
        .as_deref()
        .map(|base| Parsed::parse(base, None))
        .transpose()
        .and_then(|base| Parsed::parse(&text, base.as_ref()));
    if op == CAN_PARSE {
        return Ok(Value::from_bool(parsed.is_ok()));
    }
    let parsed = parsed.map_err(|_| vm.make_type_error("Invalid URL"))?;
    let proto = vm.web_slot(PROTOTYPE).as_ptr().unwrap();
    let obj = alloc_object_with_proto(vm, proto, 0).map_err(|_| oom(vm))?;
    let obj = vm.push_root(Value::from_object(obj));
    let params = parse_params(vm, &parsed.url)?;
    store(vm, obj, &parsed, params, params, false)?;
    Ok(vm.root_at(obj))
}

fn dispatch(vm: &mut Vm, this: Value, args: &[Value], op: u16) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let vm = scope.vm();
    if matches!(op, CTOR | CAN_PARSE) {
        return construct(vm, args, op);
    }
    let this = vm.push_root(this);
    let mut state = record(vm, this)?;
    let field = op & !SET;
    let write = op & SET != 0;
    let text = if write {
        let text = input(vm, args.first().copied().unwrap_or(Value::UNDEFINED), 0)?;
        // Coercion can itself assign to the URL or trigger a collection.
        state = record(vm, this)?;
        Some(text)
    } else {
        None
    };
    let saved = array_get(vm, state, PAIRS);
    let exposed = !saved.is_undefined();
    if field == PARAMS && !exposed {
        let list = pairs(vm, array_get(vm, state, PARAMS as usize))?;
        array_set(vm, state, PAIRS, list).map_err(|_| oom(vm))?;
        state = record(vm, this)?;
    }
    if !write && (!exposed || !matches!(field, HREF | SEARCH)) {
        return Ok(array_get(vm, state, field as usize));
    }
    let params = array_get(vm, state, PARAMS as usize);
    let replaces_query = write && matches!(field, HREF | SEARCH);
    let changed = exposed && !replaces_query && pairs(vm, params)? != saved;
    if !write && !changed {
        return Ok(array_get(vm, state, field as usize));
    }
    let params = vm.push_root(params);
    let mut parsed = if field == HREF && write {
        Parsed::parse(text.as_deref().unwrap(), None)
    } else {
        let href = array_get(vm, state, HREF as usize).as_ptr().unwrap();
        charge(vm, borrow_vm_str(vm, href).len())?;
        Parsed::parse(&borrow_vm_str(vm, href), None)
    }
    .map_err(|_| vm.make_type_error("Invalid URL"))?;
    if changed {
        let query = vm.call_value(vm.web_slot(SERIALIZE), vm.root_at(params), &[])?;
        let query = borrow_vm_str(vm, query.as_ptr().unwrap());
        parsed.url.set_query((!query.is_empty()).then_some(&query));
    }
    if let Some(text) = text {
        if field != HREF {
            parsed.assign(field, &text);
        }
    }
    let source = if replaces_query {
        parse_params(vm, &parsed.url)?
    } else {
        params
    };
    store(vm, this, &parsed, params, source, exposed)?;
    if write {
        return Ok(Value::UNDEFINED);
    }
    let state = record(vm, this)?;
    Ok(array_get(vm, state, field as usize))
}
