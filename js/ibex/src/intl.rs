//! Opt-in `icu4x` `BufferProvider` `Intl` carrier bridge (`--features intl`, LLP 1208 D5 Bar 3).
//!
//! Never links `compiled_data` or `icu_*_data`; reads an immutable `.postcard` blob via
//! [`exact_js_intl_catalogue::IntlCatalogue`]. Zero bytes are linked unless the `intl` feature
//! is explicitly opted into (P9).

use crate::host::{borrow_vm_str, TurnCounters};
use exact_js_api::RuntimeFault;
use exact_js_intl_catalogue::catalogue::ResolvedNumberOptions;
use exact_js_intl_catalogue::{
    CurrencyDisplay, DateComponents, DateTimeOptions, DateTimePattern, FormatPart, IntlCatalogue,
    ListKind, ListWidth, NumberNotation, NumberOptions, NumberStyle, PluralKind, RelativeNumeric,
    RelativeUnit, RelativeWidth, RoundingMode, StyleLength, TrailingZeroDisplay,
};
use ibex_heap::{CellHeader, CellKind, ElementsKind};
use ibex_value::{HeapPtr32, Value as JsValue};
use ibex_vm::array::{array_get, array_len};
use ibex_vm::cap_table::{CapCallback, CapSlot};
use ibex_vm::coerce::{to_number, to_string_val};
use ibex_vm::collections::SYM_ITERATOR;
use ibex_vm::compact_slow::iter_close;
use ibex_vm::object::{
    alloc_array, alloc_object_with_proto, array_push, get_prop_result, put_own_prop_unchecked,
    put_own_prop_with_attrs, read_own_slot,
};
use ibex_vm::proxy::is_callable;
use ibex_vm::shape::{PROP_CONFIGURABLE, PROP_ENUMERABLE, PROP_WRITABLE};
use ibex_vm::string::{heap_string_to_rust, value_to_bool};
use ibex_vm::{alloc_external_native_method, register_external_native, Vm, VmError};
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// Five static prelude `HostCap` slots reserved for `globalThis.Intl` when an [`IntlProvider`]
/// is attached: `[NumberFormat, DateTimeFormat, PluralRules, ListFormat, RelativeTimeFormat]`.
pub(crate) const INTL_CAP_COUNT: usize = 5;

/// Immutable `.postcard`-backed `icu4x` `BufferProvider` handle attachable to an [`crate::IbexEngine`].
#[derive(Clone)]
pub struct IntlProvider {
    catalogue: Rc<RefCell<IntlCatalogue>>,
    scratch: Rc<RefCell<String>>,
}

impl IntlProvider {
    /// Decode and verify an immutable `icu.postcard` blob (`BufferProvider`, zero compiled data).
    pub fn from_postcard(bytes: &[u8]) -> Result<Self, RuntimeFault> {
        let catalogue = IntlCatalogue::from_postcard(bytes).map_err(|detail| {
            RuntimeFault::runtime_error(format!("invalid icu.postcard blob: {detail}"))
        })?;
        Ok(Self {
            catalogue: Rc::new(RefCell::new(catalogue)),
            scratch: Rc::new(RefCell::new(String::with_capacity(64))),
        })
    }

    fn format_to_vm(
        &self,
        vm: &mut Vm,
        write: impl FnOnce(&mut IntlCatalogue, &mut String) -> Result<(), String>,
    ) -> Result<JsValue, JsValue> {
        let mut buf = self.scratch.borrow_mut();
        let result = match write(&mut self.catalogue.borrow_mut(), &mut buf) {
            Ok(()) => ibex_seam::intern_host_string(vm, &buf)
                .map_err(|_| vm.make_range_error("out of memory")),
            Err(e) => Err(vm.make_range_error(&e)),
        };
        buf.clear();
        if buf.capacity() > 1024 {
            buf.shrink_to(128);
        }
        result
    }

    pub fn validate_number_options(
        &self,
        locale: &str,
        options: &NumberOptions,
    ) -> Result<(), String> {
        self.catalogue
            .borrow_mut()
            .validate_number_options(locale, options)
    }

    pub fn validate_datetime_options(
        &self,
        locale: &str,
        options: &DateTimeOptions,
    ) -> Result<(), String> {
        self.catalogue
            .borrow_mut()
            .validate_datetime_options(locale, options)
    }

    pub fn validate_plural_options(&self, locale: &str, kind: PluralKind) -> Result<(), String> {
        self.catalogue
            .borrow_mut()
            .validate_plural_options(locale, kind)
    }

    pub fn validate_list_options(
        &self,
        locale: &str,
        kind: ListKind,
        width: ListWidth,
    ) -> Result<(), String> {
        self.catalogue
            .borrow_mut()
            .validate_list_options(locale, kind, width)
    }

    pub fn validate_locale(&self, locale: &str) -> Result<(), String> {
        self.catalogue.borrow().validate_locale(locale)
    }

    pub fn cache_len(&self) -> (usize, usize, usize, usize, usize) {
        self.catalogue.borrow().cache_len()
    }

    pub fn format_number(
        &self,
        locale: &str,
        options: &NumberOptions,
        value: f64,
    ) -> Result<String, String> {
        self.catalogue
            .borrow_mut()
            .format_number(locale, options, value)
    }

    pub fn format_number_parts(
        &self,
        locale: &str,
        options: &NumberOptions,
        value: f64,
    ) -> Result<Vec<FormatPart>, String> {
        self.catalogue
            .borrow_mut()
            .format_number_parts(locale, options, value)
    }

    pub fn format_datetime(
        &self,
        locale: &str,
        options: &DateTimeOptions,
        epoch_ms: i64,
    ) -> Result<String, String> {
        self.catalogue
            .borrow_mut()
            .format_datetime(locale, options, epoch_ms)
    }

    pub fn format_datetime_parts(
        &self,
        locale: &str,
        options: &DateTimeOptions,
        epoch_ms: i64,
    ) -> Result<Vec<FormatPart>, String> {
        self.catalogue
            .borrow_mut()
            .format_datetime_parts(locale, options, epoch_ms)
    }

    pub fn select_plural(
        &self,
        locale: &str,
        kind: PluralKind,
        value: f64,
    ) -> Result<&'static str, String> {
        self.catalogue
            .borrow_mut()
            .select_plural(locale, kind, value)
    }

    pub fn format_list(
        &self,
        locale: &str,
        kind: ListKind,
        width: ListWidth,
        items: &[&str],
    ) -> Result<String, String> {
        self.catalogue
            .borrow_mut()
            .format_list(locale, kind, width, items)
    }

    pub fn format_relative_time(
        &self,
        locale: &str,
        unit: RelativeUnit,
        width: RelativeWidth,
        numeric: RelativeNumeric,
        value: f64,
    ) -> Result<String, String> {
        self.catalogue
            .borrow_mut()
            .format_relative_time(locale, unit, width, numeric, value)
    }

    pub fn marker_count(&self) -> usize {
        self.catalogue.borrow().provider().marker_count()
    }
}

fn read_str(vm: &Vm, val: JsValue) -> Option<String> {
    if val.is_string() {
        return val
            .as_ptr()
            .map(|p| unsafe { heap_string_to_rust(&vm.heap, p) });
    }
    None
}

enum LocaleArg {
    Inline([u8; 32], u8),
    Heap(String),
}

impl LocaleArg {
    fn as_str(&self) -> &str {
        match self {
            Self::Inline(buf, len) => std::str::from_utf8(&buf[..*len as usize]).unwrap_or("en-US"),
            Self::Heap(s) => s.as_str(),
        }
    }
}

fn read_locale_arg_inline(vm: &Vm, args: &[JsValue]) -> LocaleArg {
    let cow = read_locale_arg_cow(vm, args);
    if cow.len() <= 32 {
        let mut buf = [0u8; 32];
        buf[..cow.len()].copy_from_slice(cow.as_bytes());
        LocaleArg::Inline(buf, cow.len() as u8)
    } else {
        LocaleArg::Heap(cow.into_owned())
    }
}

fn read_locale_arg_cow<'a>(vm: &'a Vm, args: &[JsValue]) -> Cow<'a, str> {
    match args.first().copied() {
        Some(v) if v.is_string() => v
            .as_ptr()
            .map_or(Cow::Borrowed("en-US"), |p| borrow_vm_str(vm, p)),
        Some(v) if v.is_object() => {
            if let Some(p) = v.as_ptr() {
                if array_len(vm, p) > 0 {
                    let first = array_get(vm, p, 0);
                    if let Some(sp) = first.as_ptr().filter(|_| first.is_string()) {
                        return borrow_vm_str(vm, sp);
                    }
                }
            }
            Cow::Borrowed("en-US")
        }
        _ => Cow::Borrowed("en-US"),
    }
}

fn read_locale_arg(vm: &Vm, args: &[JsValue]) -> String {
    read_locale_arg_cow(vm, args).into_owned()
}

fn read_option(vm: &mut Vm, opts: JsValue, key: &str) -> Result<JsValue, JsValue> {
    if !opts.is_object() {
        return Ok(JsValue::UNDEFINED);
    }
    let atom = vm.roots.atoms.intern(key);
    get_prop_result(vm, opts, atom, None)
}

fn with_opt_str<T>(
    vm: &mut Vm,
    opts: JsValue,
    key: &str,
    f: impl FnOnce(Option<&str>) -> Result<T, String>,
) -> Result<T, JsValue> {
    let val = read_option(vm, opts, key)?;
    if val.is_undefined() {
        return f(None).map_err(|e| vm.make_range_error(&e));
    }
    let text: Cow<'_, str> = if let Some(p) = val.as_ptr().filter(|_| val.is_string()) {
        borrow_vm_str(vm, p)
    } else {
        Cow::Owned(to_string_val(vm, val)?)
    };
    let out = f(Some(text.as_ref()));
    drop(text);
    out.map_err(|e| vm.make_range_error(&e))
}

fn read_opt_str(vm: &mut Vm, opts: JsValue, key: &str) -> Result<Option<String>, JsValue> {
    let val = read_option(vm, opts, key)?;
    if val.is_undefined() {
        return Ok(None);
    }
    Ok(Some(match read_str(vm, val) {
        Some(s) => s,
        None => to_string_val(vm, val)?,
    }))
}

fn read_opt_bool(vm: &mut Vm, opts: JsValue, key: &str) -> Result<Option<bool>, JsValue> {
    let val = read_option(vm, opts, key)?;
    if val.is_undefined() {
        return Ok(None);
    }
    let truthy = if let Some(b) = val.as_bool() {
        b
    } else if val.is_null() {
        false
    } else if let Some(n) = val.as_f64() {
        n != 0.0 && !n.is_nan()
    } else if let Some(p) = val.as_ptr().filter(|_| val.is_string()) {
        unsafe { ibex_vm::string::string_parts(&vm.heap, p).2 != 0 }
    } else {
        true
    };
    Ok(Some(truthy))
}

fn fraction_digits(vm: &mut Vm, val: JsValue, key: &str) -> Result<Option<u8>, JsValue> {
    if val.is_undefined() {
        return Ok(None);
    }
    // ECMA-402 DefaultNumberOption checks the bounds before truncation.
    let n = to_number(vm, val)?;
    if !(0.0..=100.0).contains(&n) {
        return Err(vm.make_range_error(&format!("out-of-range option {key}")));
    }
    Ok(Some(n as u8))
}

fn read_style(vm: &mut Vm, opts: JsValue, key: &str) -> Result<Option<StyleLength>, JsValue> {
    use StyleLength::*;
    with_opt_str(vm, opts, key, |opt| {
        let Some(name) = opt else {
            return Ok(None);
        };
        [Full, Long, Medium, Short]
            .into_iter()
            .find(|style| style.as_str() == name)
            .map(Some)
            .ok_or_else(|| format!("unsupported Intl style: {name}"))
    })
}

fn make_formatter_obj(vm: &mut Vm, method_name: &str, cb: CapCallback) -> Result<JsValue, JsValue> {
    let obj = alloc_object_with_proto(vm, vm.roots.intrinsics.object_proto, 1)
        .map_err(|_| vm.make_range_error("out of memory"))?;
    bind_formatter_method(
        vm,
        obj,
        method_name,
        cb,
        PROP_WRITABLE | PROP_CONFIGURABLE | PROP_ENUMERABLE,
    )
}

fn bind_formatter_method(
    vm: &mut Vm,
    obj_ptr: HeapPtr32,
    method_name: &str,
    cb: CapCallback,
    attrs: u8,
) -> Result<JsValue, JsValue> {
    let mut scope = vm.root_scope();
    let h_obj = scope.root(JsValue::from_object(obj_ptr));
    let (fn_val, _) = scope
        .vm()
        .mint_host_cap(method_name, cb)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let h_fn = scope.root(fn_val);
    let atom = scope.vm().roots.atoms.intern(method_name);
    let obj_live = scope.get_ptr(h_obj);
    let fn_live = scope.get(h_fn);
    put_own_prop_with_attrs(scope.vm(), obj_live, atom, fn_live, attrs)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    Ok(scope.get(h_obj))
}

fn parse_number_options(vm: &mut Vm, opts: JsValue) -> Result<NumberOptions, JsValue> {
    let mut scope = vm.root_scope();
    let r_opts = scope.root(opts).index();
    let vm = scope.vm();
    let is_compact = with_opt_str(vm, vm.root_at(r_opts), "notation", |opt| match opt {
        None | Some("standard") => Ok(false),
        Some("compact") => Ok(true),
        Some(other) => Err(format!("unsupported NumberFormat notation: {other}")),
    })?;
    enum StyleKind {
        Decimal,
        Percent,
        Currency,
    }
    let style_kind = with_opt_str(vm, vm.root_at(r_opts), "style", |opt| match opt {
        None | Some("decimal") => Ok(StyleKind::Decimal),
        Some("percent") => Ok(StyleKind::Percent),
        Some("currency") => Ok(StyleKind::Currency),
        Some(other) => Err(format!("unsupported NumberFormat style: {other}")),
    })?;
    let style = match style_kind {
        StyleKind::Decimal => NumberStyle::Decimal,
        StyleKind::Percent => NumberStyle::Percent,
        StyleKind::Currency => {
            let code = read_opt_str(vm, vm.root_at(r_opts), "currency")?
                .ok_or_else(|| vm.make_type_error("currency code is required"))?;
            if !(code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic())) {
                return Err(vm.make_range_error(&format!("invalid ISO currency code: {code}")));
            }
            let display =
                with_opt_str(vm, vm.root_at(r_opts), "currencyDisplay", |opt| match opt {
                    None | Some("symbol") => Ok(CurrencyDisplay::Symbol),
                    Some("narrowSymbol") => Ok(CurrencyDisplay::NarrowSymbol),
                    Some("code") => Ok(CurrencyDisplay::Code),
                    Some(other) => {
                        Err(format!("unsupported NumberFormat currencyDisplay: {other}"))
                    }
                })?;
            NumberStyle::Currency { code, display }
        }
    };
    // SetNumberFormatDigitOptions reads both limits before the rounding options.
    // Keep them rooted until conversion since getters and valueOf can run JS.
    const MIN: &str = "minimumFractionDigits";
    const MAX: &str = "maximumFractionDigits";
    let mut read_limit = |key| {
        let vm = scope.vm();
        read_option(vm, vm.root_at(r_opts), key).map(|v| scope.root(v).index())
    };
    let r_min = read_limit(MIN)?;
    let r_max = read_limit(MAX)?;
    let vm = scope.vm();
    let rounding_mode = with_opt_str(vm, vm.root_at(r_opts), "roundingMode", |opt| match opt {
        None => Ok(RoundingMode::default()),
        Some(name) => RoundingMode::from_name(name)
            .ok_or_else(|| format!("unsupported NumberFormat roundingMode: {name}")),
    })?;
    let trailing_zero_display = with_opt_str(
        vm,
        vm.root_at(r_opts),
        "trailingZeroDisplay",
        |opt| match opt {
            None | Some("auto") => Ok(TrailingZeroDisplay::Auto),
            Some("stripIfInteger") => Ok(TrailingZeroDisplay::StripIfInteger),
            Some(other) => Err(format!(
                "unsupported NumberFormat trailingZeroDisplay: {other}"
            )),
        },
    )?;
    let min_fraction_digits = fraction_digits(vm, vm.root_at(r_min), MIN)?;
    let max_fraction_digits = fraction_digits(vm, vm.root_at(r_max), MAX)?;
    if let (Some(min), Some(max)) = (min_fraction_digits, max_fraction_digits) {
        if min > max {
            return Err(
                vm.make_range_error("minimumFractionDigits cannot exceed maximumFractionDigits")
            );
        }
    }
    let notation = if is_compact {
        with_opt_str(vm, vm.root_at(r_opts), "compactDisplay", |opt| match opt {
            None | Some("short") => Ok(NumberNotation::CompactShort),
            Some("long") => Ok(NumberNotation::CompactLong),
            Some(other) => Err(format!("unsupported NumberFormat compactDisplay: {other}")),
        })?
    } else {
        NumberNotation::Standard
    };
    Ok(NumberOptions {
        style,
        notation,
        use_grouping: read_opt_bool(vm, vm.root_at(r_opts), "useGrouping")?.unwrap_or(true),
        min_fraction_digits,
        max_fraction_digits,
        rounding_mode,
        trailing_zero_display,
    })
}

struct Formatter {
    name: &'static str,
    prototype: &'static str,
    methods: &'static str,
}

const NUMBER: Formatter = Formatter {
    name: "NumberFormat",
    prototype: "\0@intl_number_proto",
    methods: "\0@intl_number_methods",
};
const DATETIME: Formatter = Formatter {
    name: "DateTimeFormat",
    prototype: "\0@intl_datetime_proto",
    methods: "\0@intl_datetime_methods",
};
const RESOLVED_OPTIONS: u16 = 0;
const FORMAT_TO_PARTS: u16 = 1;

// Read only a receiver's own internal slot. A proxy or an object inheriting the
// formatter must fail the brand check without running guest code.
fn internal_slot(vm: &Vm, object: JsValue, key: &str) -> Option<JsValue> {
    let ptr = object.as_ptr().filter(|_| object.is_object())?;
    // The receiver is a live VM object and this lookup cannot allocate or run JS.
    let header = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if header.kind() != Some(CellKind::Object) {
        return None;
    }
    let desc = vm
        .shapes
        .lookup(header.extra, vm.roots.atoms.lookup_internal(key)?)?;
    Some(read_own_slot(vm, ptr, desc.slot))
}

fn call_formatter_method(
    vm: &mut Vm,
    this: JsValue,
    args: &[JsValue],
    op: u16,
    kind: &Formatter,
) -> Result<JsValue, JsValue> {
    let methods = internal_slot(vm, this, kind.methods)
        .ok_or_else(|| vm.make_type_error(&format!("expected an Intl.{} receiver", kind.name)))?;
    // The private callback takes no arguments for options and exactly one for
    // parts, including undefined when formatToParts() omitted its argument.
    let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let inputs = if op == FORMAT_TO_PARTS {
        std::slice::from_ref(&value)
    } else {
        &[]
    };
    vm.call_value(methods, JsValue::UNDEFINED, inputs)
}

fn install_intl_constructor(
    vm: &mut Vm,
    name: &str,
    cb: CapCallback,
) -> Result<(JsValue, CapSlot), VmError> {
    let (kind, module) = match name {
        "NumberFormat" => (
            &NUMBER,
            register_external_native(vm, |vm, this, args, op| {
                call_formatter_method(vm, this, args, op, &NUMBER)
            }),
        ),
        "DateTimeFormat" => (
            &DATETIME,
            register_external_native(vm, |vm, this, args, op| {
                call_formatter_method(vm, this, args, op, &DATETIME)
            }),
        ),
        _ => return vm.mint_host_cap(name, cb),
    };
    let mut scope = vm.root_scope();
    let parent = scope.vm_ref().roots.intrinsics.object_proto;
    let proto = alloc_object_with_proto(scope.vm(), parent, 3).map_err(|_| VmError::OutOfMemory)?;
    let h_proto = scope.root(JsValue::from_object(proto));
    let attrs = PROP_WRITABLE | PROP_CONFIGURABLE;
    for (name, op) in [
        ("resolvedOptions", RESOLVED_OPTIONS),
        ("formatToParts", FORMAT_TO_PARTS),
    ] {
        let method = alloc_external_native_method(scope.vm(), name, module, op)
            .map_err(|_| VmError::OutOfMemory)?;
        let atom = scope.vm().roots.atoms.intern(name);
        let proto = scope.get_ptr(h_proto);
        put_own_prop_with_attrs(scope.vm(), proto, atom, JsValue::from_object(method), attrs)
            .map_err(|_| VmError::OutOfMemory)?;
    }
    let global = scope.vm_ref().roots.intrinsics.global_obj;
    let slot = scope.vm().roots.atoms.intern_internal(kind.prototype);
    let proto = scope.get(h_proto);
    put_own_prop_with_attrs(scope.vm(), global, slot, proto, 0)
        .map_err(|_| VmError::OutOfMemory)?;
    let proto = scope.get(h_proto);
    let (ctor, slot) = scope.vm().mint_host_ctor_cap(kind.name, proto, cb)?;
    let h_ctor = scope.root(ctor);
    let atom = scope.vm().roots.atoms.intern("constructor");
    let proto = scope.get_ptr(h_proto);
    put_own_prop_with_attrs(scope.vm(), proto, atom, ctor, attrs)
        .map_err(|_| VmError::OutOfMemory)?;
    Ok((scope.get(h_ctor), slot))
}

fn make_formatter(
    vm: &mut Vm,
    kind: &Formatter,
    format: CapCallback,
    methods: Rc<dyn Fn(&mut Vm, CapSlot, &[JsValue]) -> Result<JsValue, JsValue>>,
) -> Result<JsValue, JsValue> {
    let global = JsValue::from_object(vm.roots.intrinsics.global_obj);
    let proto = internal_slot(vm, global, kind.prototype)
        .and_then(|v| v.as_ptr())
        .ok_or_else(|| vm.make_type_error(&format!("Intl.{} is not installed", kind.name)))?;
    let obj =
        alloc_object_with_proto(vm, proto, 2).map_err(|_| vm.make_range_error("out of memory"))?;
    let obj = bind_formatter_method(vm, obj, "format", format, PROP_WRITABLE | PROP_CONFIGURABLE)?;
    let mut scope = vm.root_scope();
    let handle = scope.root(obj);
    let (methods, _) = scope
        .vm()
        .mint_reentrant_host_cap(kind.name, methods)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let atom = scope.vm().roots.atoms.intern_internal(kind.methods);
    let obj = scope.get_ptr(handle);
    put_own_prop_with_attrs(scope.vm(), obj, atom, methods, 0)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    Ok(scope.get(handle))
}

fn number_options_object(
    vm: &mut Vm,
    resolved: &ResolvedNumberOptions,
) -> Result<JsValue, JsValue> {
    enum Field<'a> {
        Text(&'a str),
        Digits(u8),
        Disabled,
    }
    use Field::*;
    let mut scope = vm.root_scope();
    let parent = scope.vm_ref().roots.intrinsics.object_proto;
    let obj = alloc_object_with_proto(scope.vm(), parent, 19)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let handle = scope.root(JsValue::from_object(obj));
    let mut set = |key: &str, value: Field| {
        let val = match value {
            Text(s) => ibex_seam::intern_host_string(scope.vm(), s)
                .map_err(|_| scope.vm().make_range_error("out of memory"))?,
            Digits(n) => JsValue::from_i32(n.into()),
            Disabled => JsValue::from_bool(false),
        };
        let atom = scope.vm().roots.atoms.intern(key);
        let obj = scope.get_ptr(handle);
        put_own_prop_unchecked(scope.vm(), obj, atom, val)
            .map_err(|_| scope.vm().make_range_error("out of memory"))
    };
    let opts = &resolved.options;
    set("locale", Text(&resolved.locale))?;
    set("numberingSystem", Text(resolved.numbering_system.as_str()))?;
    match &opts.style {
        NumberStyle::Decimal => set("style", Text("decimal"))?,
        NumberStyle::Percent => set("style", Text("percent"))?,
        NumberStyle::Currency { code, display } => {
            set("style", Text("currency"))?;
            set("currency", Text(code))?;
            let display = match display {
                CurrencyDisplay::Symbol => "symbol",
                CurrencyDisplay::NarrowSymbol => "narrowSymbol",
                CurrencyDisplay::Code => "code",
            };
            set("currencyDisplay", Text(display))?;
            set("currencySign", Text("standard"))?;
        }
    }
    let min = opts.min_fraction_digits.unwrap_or(0);
    let max = opts.max_fraction_digits.unwrap_or(0);
    set("minimumIntegerDigits", Digits(1))?;
    set("minimumFractionDigits", Digits(min))?;
    set("maximumFractionDigits", Digits(max))?;
    let combined = opts.max_fraction_digits.is_none();
    if combined {
        set("minimumSignificantDigits", Digits(1))?;
        set("maximumSignificantDigits", Digits(2))?;
    }
    let compact = match opts.notation {
        NumberNotation::Standard => None,
        NumberNotation::CompactShort => Some("short"),
        NumberNotation::CompactLong => Some("long"),
    };
    let grouping = match (opts.use_grouping, compact) {
        (false, _) => Disabled,
        (true, None) => Text("auto"),
        (true, Some(_)) => Text("min2"),
    };
    set("useGrouping", grouping)?;
    if let Some(display) = compact {
        set("notation", Text("compact"))?;
        set("compactDisplay", Text(display))?;
    } else {
        set("notation", Text("standard"))?;
    }
    set("signDisplay", Text("auto"))?;
    set("roundingIncrement", Digits(1))?;
    set("roundingMode", Text(opts.rounding_mode.name()))?;
    let priority = if combined { "morePrecision" } else { "auto" };
    set("roundingPriority", Text(priority))?;
    let trailing = match opts.trailing_zero_display {
        TrailingZeroDisplay::Auto => "auto",
        TrailingZeroDisplay::StripIfInteger => "stripIfInteger",
    };
    set("trailingZeroDisplay", Text(trailing))?;
    Ok(scope.get(handle))
}

fn make_number_format_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg_inline(vm, args);
        let opts_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let opts = parse_number_options(vm, opts_val)?;
        let resolved = Rc::new(
            provider
                .catalogue
                .borrow_mut()
                .resolve_number_options(locale.as_str(), opts)
                .map_err(|e| vm.make_range_error(&e))?,
        );
        let format_prov = provider.clone();
        let fmt = resolved.clone();
        let format = Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
            let raw = args.first().copied().unwrap_or(JsValue::UNDEFINED);
            let num = to_number(vm, raw)?;
            format_prov.format_to_vm(vm, |cat, buf| {
                cat.format_number_into(&fmt.locale, &fmt.options, num, buf)
            })
        });
        let parts_prov = provider.clone();
        let methods = Rc::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
            let Some(&raw) = args.first() else {
                return number_options_object(vm, &resolved);
            };
            let num = to_number(vm, raw)?;
            let parts = parts_prov
                .format_number_parts(&resolved.locale, &resolved.options, num)
                .map_err(|e| vm.make_range_error(&e))?;
            parts_array(vm, &parts)
        });
        make_formatter(vm, &NUMBER, format, methods)
    })
}

/// The array of `{type, value}` objects an ECMA-402 `formatToParts` call returns.
fn parts_array(vm: &mut Vm, parts: &[FormatPart]) -> Result<JsValue, JsValue> {
    let mut scope = vm.root_scope();
    let type_atom = scope.vm().roots.atoms.intern("type");
    let value_atom = scope.vm().roots.atoms.intern("value");
    let arr_ptr = alloc_array(scope.vm(), parts.len(), ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let h_arr = scope.root(JsValue::from_object(arr_ptr));
    for part in parts {
        let mut row = scope.sub_scope();
        let proto = row.vm_ref().roots.intrinsics.object_proto;
        let entry = alloc_object_with_proto(row.vm(), proto, 2)
            .map_err(|_| row.vm().make_range_error("out of memory"))?;
        let h_entry = row.root(JsValue::from_object(entry));
        for (atom, text) in [
            (type_atom, part.part_type),
            (value_atom, part.value.as_str()),
        ] {
            let value = ibex_seam::intern_host_string(row.vm(), text)
                .map_err(|_| row.vm().make_range_error("out of memory"))?;
            let entry = row.get_ptr(h_entry);
            put_own_prop_unchecked(row.vm(), entry, atom, value)
                .map_err(|_| row.vm().make_range_error("out of memory"))?;
        }
        let arr = row.get_ptr(h_arr);
        let entry = row.get(h_entry);
        array_push(row.vm(), arr, entry).map_err(|_| row.vm().make_range_error("out of memory"))?;
    }
    Ok(scope.get(h_arr))
}

fn parse_datetime_options(vm: &mut Vm, root: usize) -> Result<DateTimeOptions, JsValue> {
    let time_zone = read_opt_str(vm, vm.root_at(root), "timeZone")?;
    let mut components = DateComponents::default();
    for key in ["weekday", "year", "month", "day"] {
        with_opt_str(vm, vm.root_at(root), key, |opt| {
            if let Some(value) = opt {
                components.set(key, value)?;
            }
            Ok(())
        })?;
    }
    let options = DateTimeOptions {
        date_style: read_style(vm, vm.root_at(root), "dateStyle")?,
        time_style: read_style(vm, vm.root_at(root), "timeStyle")?,
        time_zone,
        components,
    };
    options
        .validate_styles()
        .map_err(|e| vm.make_type_error(e))?;
    Ok(options)
}

fn datetime_argument(vm: &mut Vm, args: &[JsValue]) -> Result<i64, JsValue> {
    let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if value.is_undefined() {
        return Ok(vm.host_env.now_epoch_ms());
    }
    let ms = to_number(vm, value)?;
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return Err(vm.make_range_error("Invalid time value"));
    }
    Ok(ms.trunc() as i64)
}

fn make_datetime_format_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
            parse_datetime_options(scope.vm(), h_opts.index())?
        };
        let (pattern, zone) = provider
            .catalogue
            .borrow_mut()
            .resolve_datetime_options(&locale, &opts)
            .map_err(|e| vm.make_range_error(&e))?;
        let state = Rc::new((locale, opts, pattern, zone));
        let format_prov = provider.clone();
        let fmt_state = state.clone();
        let format = Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
            let ms = datetime_argument(vm, args)?;
            format_prov.format_to_vm(vm, |cat, buf| {
                cat.format_datetime_into(&fmt_state.0, &fmt_state.1, ms, buf)
            })
        });
        let parts_prov = provider.clone();
        let methods = Rc::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
            if args.is_empty() {
                return datetime_options_object(vm, &state.2, state.3);
            }
            let ms = datetime_argument(vm, args)?;
            let parts = parts_prov
                .format_datetime_parts(&state.0, &state.1, ms)
                .map_err(|e| vm.make_range_error(&e))?;
            parts_array(vm, &parts)
        });
        make_formatter(vm, &DATETIME, format, methods)
    })
}

fn datetime_options_object(
    vm: &mut Vm,
    options: &DateTimePattern,
    zone: &str,
) -> Result<JsValue, JsValue> {
    let fields = [
        ("locale", Some(options.locale.as_str())),
        ("calendar", Some(options.calendar)),
        ("numberingSystem", Some(options.numbering_system.as_str())),
        ("timeZone", Some(zone)),
        ("hourCycle", options.hour_cycle),
        ("hour12", options.hour_cycle),
        ("weekday", options.weekday),
        ("era", options.era),
        ("year", options.year),
        ("month", options.month),
        ("day", options.day),
        ("dateStyle", options.date_style.map(StyleLength::as_str)),
        ("timeStyle", options.time_style.map(StyleLength::as_str)),
    ];
    let mut scope = vm.root_scope();
    let proto = scope.vm_ref().roots.intrinsics.object_proto;
    let ptr = alloc_object_with_proto(scope.vm(), proto, fields.len() as u16)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let obj = scope.root(JsValue::from_object(ptr));
    for (key, text) in fields {
        let Some(text) = text else { continue };
        let atom = scope.vm().roots.atoms.intern(key);
        let value = if key == "hour12" {
            JsValue::from_bool(matches!(text, "h11" | "h12"))
        } else {
            ibex_seam::intern_host_string(scope.vm(), text)
                .map_err(|_| scope.vm().make_range_error("out of memory"))?
        };
        let ptr = scope.get_ptr(obj);
        put_own_prop_unchecked(scope.vm(), ptr, atom, value)
            .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    }
    Ok(scope.get(obj))
}

fn make_plural_rules_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let kind = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(opts_val);
            let o = scope.get(h_opts);
            with_opt_str(scope.vm(), o, "type", |opt| match opt {
                Some("ordinal") => Ok(PluralKind::Ordinal),
                None | Some("cardinal") => Ok(PluralKind::Cardinal),
                Some(other) => Err(format!("unsupported PluralRules type: {other}")),
            })?
        };
        provider
            .validate_plural_options(&locale, kind)
            .map_err(|e| vm.make_range_error(&e))?;
        let prov = provider.clone();
        make_formatter_obj(
            vm,
            "select",
            Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
                let raw = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let num = to_number(vm, raw)?;
                let cat = prov
                    .select_plural(&locale, kind, num)
                    .map_err(|e| vm.make_range_error(&e))?;
                ibex_seam::intern_host_string(vm, cat)
                    .map_err(|_| vm.make_range_error("out of memory"))
            }),
        )
    })
}

/// ECMA-402 §13.1.5 `StringListFromIterable(iterable)` bounded by VM fuel, deadline, and
/// `max_heap_bytes` (`charge_aux` / `release_aux`) so sparse arrays or hostile iterables
/// cannot cause host OOM outside VM containment.
fn collect_string_list_from_iterable(
    vm: &mut Vm,
    list_val: JsValue,
) -> Result<Vec<String>, JsValue> {
    if list_val.is_undefined() {
        return Ok(Vec::new());
    }
    if list_val.is_null() {
        return Err(vm.make_type_error("ListFormat.format requires an iterable of strings"));
    }
    let mut scope = vm.root_scope();
    let h_list = scope.root(list_val);
    let a_iter = scope.vm().roots.atoms.intern_symbol(SYM_ITERATOR);
    let list_live = scope.get(h_list);
    let iter_method = get_prop_result(scope.vm(), list_live, a_iter, None)?;
    if !is_callable(scope.vm_ref(), iter_method) {
        return Err(scope
            .vm()
            .make_type_error("ListFormat.format requires an iterable of strings"));
    }
    let h_iter_fn = scope.root(iter_method);
    let target = scope.get(h_list);
    let callee = scope.get(h_iter_fn);
    let iter_obj = scope.vm().call_value(callee, target, &[])?;
    if !iter_obj.is_object() {
        return Err(scope
            .vm()
            .make_type_error("Iterator result is not an object"));
    }
    let h_iter = scope.root(iter_obj);
    let a_next = scope.vm().roots.atoms.intern("next");
    let iter_live = scope.get(h_iter);
    let next_fn = get_prop_result(scope.vm(), iter_live, a_next, None)?;
    if !is_callable(scope.vm_ref(), next_fn) {
        return Err(scope.vm().make_type_error("Iterator next is not callable"));
    }
    let h_next = scope.root(next_fn);
    let a_done = scope.vm().roots.atoms.intern("done");
    let a_val = scope.vm().roots.atoms.intern("value");

    let mut owned: Vec<String> = Vec::new();
    let mut aux_charged: usize = 0;
    let mut steps: usize = 0;

    let res: Result<(), JsValue> = (|| loop {
        if (steps & 63) == 0 {
            scope
                .vm()
                .charge_runtime_fuel(64)
                .map_err(|_| JsValue::UNDEFINED)?;
        }
        steps += 1;

        let mut iter_scope = scope.sub_scope();
        let next_live = iter_scope.get(h_next);
        let iter_live = iter_scope.get(h_iter);
        let step = iter_scope.vm().call_value(next_live, iter_live, &[])?;
        if !step.is_object() {
            return Err(iter_scope
                .vm()
                .make_type_error("Iterator result is not an object"));
        }
        let h_step = iter_scope.root(step);
        let step_live = iter_scope.get(h_step);
        let done_v = get_prop_result(iter_scope.vm(), step_live, a_done, None)?;
        if unsafe { value_to_bool(iter_scope.vm_ref().heap.cage_base(), done_v) } {
            return Ok(());
        }
        let step_live = iter_scope.get(h_step);
        let item = get_prop_result(iter_scope.vm(), step_live, a_val, None)?;
        if !item.is_string() {
            let err = iter_scope
                .vm()
                .make_type_error("ListFormat.format iterable yielded non-string element");
            let iter_live = iter_scope.get(h_iter);
            let _ = iter_close(iter_scope.vm(), iter_live, true);
            return Err(err);
        }
        let s = unsafe { heap_string_to_rust(&iter_scope.vm_ref().heap, item.as_ptr().unwrap()) };
        let delta = s.capacity().saturating_add(std::mem::size_of::<String>());
        if iter_scope.vm().heap.charge_aux(delta).is_err() {
            iter_scope.vm().heap.latch_oom();
            let err = iter_scope.vm().make_range_error("out of memory");
            let iter_live = iter_scope.get(h_iter);
            let _ = iter_close(iter_scope.vm(), iter_live, true);
            return Err(err);
        }
        aux_charged = aux_charged.saturating_add(delta);
        if owned.try_reserve(1).is_err() {
            iter_scope.vm().heap.latch_oom();
            return Err(iter_scope.vm().make_range_error("out of memory"));
        }
        owned.push(s);
    })();

    scope.vm().heap.release_aux(aux_charged);
    res?;
    Ok(owned)
}

fn make_list_format_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let (kind, width) = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(opts_val);
            let o = scope.get(h_opts);
            let kind = with_opt_str(scope.vm(), o, "type", |opt| match opt {
                None | Some("conjunction") => Ok(ListKind::Conjunction),
                Some("disjunction") => Ok(ListKind::Disjunction),
                Some("unit") => Ok(ListKind::Unit),
                Some(other) => Err(format!("unsupported ListFormat type: {other}")),
            })?;
            let o = scope.get(h_opts);
            let width = with_opt_str(scope.vm(), o, "style", |opt| match opt {
                None | Some("long") => Ok(ListWidth::Long),
                Some("short") => Ok(ListWidth::Short),
                Some("narrow") => Ok(ListWidth::Narrow),
                Some(other) => Err(format!("unsupported ListFormat style: {other}")),
            })?;
            (kind, width)
        };
        provider
            .validate_list_options(&locale, kind, width)
            .map_err(|e| vm.make_range_error(&e))?;
        let prov = provider.clone();
        make_formatter_obj(
            vm,
            "format",
            Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
                let list_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let owned = collect_string_list_from_iterable(vm, list_val)?;
                let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
                prov.format_to_vm(vm, |cat, buf| {
                    cat.format_list_into(&locale, kind, width, &refs, buf)
                })
            }),
        )
    })
}

fn make_relative_time_format_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let (width, numeric) = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(opts_val);
            let o = scope.get(h_opts);
            let width = with_opt_str(scope.vm(), o, "style", |opt| match opt {
                None | Some("long") => Ok(RelativeWidth::Long),
                Some("short") => Ok(RelativeWidth::Short),
                Some("narrow") => Ok(RelativeWidth::Narrow),
                Some(other) => Err(format!("unsupported RelativeTimeFormat style: {other}")),
            })?;
            let o = scope.get(h_opts);
            let numeric = with_opt_str(scope.vm(), o, "numeric", |opt| match opt {
                None | Some("always") => Ok(RelativeNumeric::Always),
                Some("auto") => Ok(RelativeNumeric::Auto),
                Some(other) => Err(format!("unsupported RelativeTimeFormat numeric: {other}")),
            })?;
            (width, numeric)
        };
        provider
            .validate_locale(&locale)
            .map_err(|e| vm.make_range_error(&e))?;
        let prov = provider.clone();
        make_formatter_obj(
            vm,
            "format",
            Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
                let raw_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let raw_unit = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
                let (value, unit) = {
                    let mut scope = vm.root_scope();
                    let h_unit = scope.root(raw_unit);
                    let value = to_number(scope.vm(), raw_val)?;
                    let unit_live = scope.get(h_unit);
                    let unit_text: Cow<'_, str> =
                        if let Some(p) = unit_live.as_ptr().filter(|_| unit_live.is_string()) {
                            borrow_vm_str(scope.vm_ref(), p)
                        } else {
                            Cow::Owned(to_string_val(scope.vm(), unit_live)?)
                        };
                    let parsed = match unit_text.as_ref() {
                        "second" | "seconds" => Ok(RelativeUnit::Second),
                        "minute" | "minutes" => Ok(RelativeUnit::Minute),
                        "hour" | "hours" => Ok(RelativeUnit::Hour),
                        "day" | "days" => Ok(RelativeUnit::Day),
                        "week" | "weeks" => Ok(RelativeUnit::Week),
                        "month" | "months" => Ok(RelativeUnit::Month),
                        "quarter" | "quarters" => Ok(RelativeUnit::Quarter),
                        "year" | "years" => Ok(RelativeUnit::Year),
                        other => Err(format!("unsupported RelativeTimeFormat unit: {other}")),
                    };
                    drop(unit_text);
                    let unit = parsed.map_err(|e| scope.vm().make_range_error(&e))?;
                    (value, unit)
                };
                prov.format_to_vm(vm, |cat, buf| {
                    cat.format_relative_time_into(&locale, unit, width, numeric, value, buf)
                })
            }),
        )
    })
}

/// Append the 5 per-turn `(CapSlot, CapCallback)` pairs backing `globalThis.Intl` directly into
/// `out` without an intermediate `Vec`.
pub(crate) fn push_intl_callbacks(
    provider: &IntlProvider,
    slots: &[CapSlot],
    out: &mut Vec<(CapSlot, CapCallback)>,
) {
    debug_assert_eq!(slots.len(), INTL_CAP_COUNT);
    out.push((slots[0], make_number_format_ctor(provider.clone())));
    out.push((slots[1], make_datetime_format_ctor(provider.clone())));
    out.push((slots[2], make_plural_rules_ctor(provider.clone())));
    out.push((slots[3], make_list_format_ctor(provider.clone())));
    out.push((slots[4], make_relative_time_format_ctor(provider.clone())));
}

/// How [`install_intl_globals`] backs its five `HostCap` slots.
pub(crate) enum IntlMode<'a> {
    /// Placeholders for `RealmTemplate` init probing, counted like the prelude's.
    Probe(Arc<TurnCounters>),
    /// Live `IntlProvider` callbacks for fresh `.ibc` evaluation.
    Live(&'a IntlProvider),
}

/// Install `globalThis.Intl` backed by the slots `mode` names.
pub(crate) fn install_intl_globals(
    vm: &mut Vm,
    mode: IntlMode<'_>,
) -> Result<Vec<CapSlot>, VmError> {
    let names = [
        NUMBER.name,
        DATETIME.name,
        "PluralRules",
        "ListFormat",
        "RelativeTimeFormat",
    ];
    let mut scope = vm.root_scope();
    let mut slots = Vec::with_capacity(INTL_CAP_COUNT);
    let mut fn_handles = Vec::with_capacity(INTL_CAP_COUNT);
    let cbs: [CapCallback; INTL_CAP_COUNT] = match mode {
        IntlMode::Live(p) => [
            make_number_format_ctor(p.clone()),
            make_datetime_format_ctor(p.clone()),
            make_plural_rules_ctor(p.clone()),
            make_list_format_ctor(p.clone()),
            make_relative_time_format_ctor(p.clone()),
        ],
        IntlMode::Probe(calls) => std::array::from_fn(|_| crate::host::probe_cap(calls.clone())),
    };
    for (name, cb) in names.iter().zip(cbs) {
        let (val, slot) = install_intl_constructor(scope.vm(), name, cb)?;
        fn_handles.push(scope.root(val));
        slots.push(slot);
    }
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let intl_ptr = alloc_object_with_proto(scope.vm(), op, 6).map_err(|_| VmError::OutOfMemory)?;
    let h_intl = scope.root(JsValue::from_object(intl_ptr));
    for (idx, name) in names.iter().enumerate() {
        let atom = scope.vm().roots.atoms.intern(name);
        let i_ptr = scope.get_ptr(h_intl);
        let fn_val = scope.get(fn_handles[idx]);
        put_own_prop_unchecked(scope.vm(), i_ptr, atom, fn_val)
            .map_err(|_| VmError::OutOfMemory)?;
    }
    let intl_val = scope.get(h_intl);
    scope.vm().set_global("Intl", intl_val)?;
    Ok(slots)
}

#[cfg(test)]
#[test]
fn large_format_results_leave_bounded_scratch_space() {
    let blob = exact_js_intl_pack::pack_base(&exact_js_intl_pack::PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .unwrap();
    let provider = IntlProvider::from_postcard(&blob).unwrap();
    let mut vm = Vm::new(Default::default()).unwrap();
    let item = "x".repeat(8192);
    let text = provider
        .format_to_vm(&mut vm, |cat, out| {
            cat.format_list_into(
                "en-US",
                ListKind::Conjunction,
                ListWidth::Long,
                &[&item],
                out,
            )
        })
        .unwrap();
    assert_eq!(read_str(&vm, text).unwrap(), item);
    assert!(provider.scratch.borrow().capacity() <= 1024);
}
