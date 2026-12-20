//! JS value and security-policy helpers for `serve_js` (`+net` feature only).

use super::net_rt::SecurityPolicy;
use ibex_heap::{ArrayBufferCell, CellHeader, CellKind, TypedArrayCell, TypedArrayKind};
use ibex_value::Value as JsValue;
use ibex_vm::Vm;
use ibex_vm::array::{alloc_array, array_get, array_len, array_push};
use ibex_vm::coerce::to_string_val;
use ibex_vm::object::{get_prop_by_atom, put_own_prop_unchecked};
use ibex_vm::stack_trace::make_error_with_proto;
use ibex_vm::typed_array::{
    alloc_array_buffer_from_box, alloc_typed_array_view, is_typed_array_detached,
};
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};

pub(super) fn make_err(vm: &mut Vm, msg: &str) -> JsValue {
    let proto = vm.roots.intrinsics.error_proto;
    make_error_with_proto(vm, proto, "Error", msg)
}

pub(super) fn alloc_str(vm: &mut Vm, s: &str) -> Result<JsValue, JsValue> {
    vm.alloc_str(s)
        .map(JsValue::from_string)
        .map_err(|_| make_err(vm, "out of memory allocating string"))
}

pub(super) fn set_prop(
    vm: &mut Vm,
    obj_root: usize,
    key: &str,
    val: JsValue,
) -> Result<(), JsValue> {
    let r_val = vm.push_root(val);
    let atom = vm.roots.atoms.intern(key);
    let ptr = vm.root_at(obj_root).as_ptr().unwrap();
    let v = vm.root_at(r_val);
    let res = put_own_prop_unchecked(vm, ptr, atom, v)
        .map_err(|_| make_err(vm, "out of memory setting property"));
    vm.pop_roots(r_val);
    res
}

pub(super) fn construct_via_reflect(
    vm: &mut Vm,
    ctor: JsValue,
    args: &[JsValue],
) -> Result<JsValue, JsValue> {
    let r_ctor = vm.push_root(ctor);
    let mut rooted_args = Vec::with_capacity(args.len());
    for &a in args {
        rooted_args.push(vm.push_root(a));
    }
    let arr = alloc_array(vm, args.len(), ibex_heap::ElementsKind::PackedValues)
        .map_err(|_| make_err(vm, "OOM allocating construct args"))?;
    let r_arr = vm.push_root(JsValue::from_object(arr));
    for ra in rooted_args {
        let v = vm.root_at(ra);
        let live_arr = vm.root_at(r_arr).as_ptr().unwrap();
        array_push(vm, live_arr, v).map_err(|_| make_err(vm, "OOM pushing construct arg"))?;
    }
    let reflect = vm.get_global("Reflect");
    let a_construct = vm.roots.atoms.intern("construct");
    let construct_fn = get_prop_by_atom(vm, reflect, a_construct);
    let r_reflect = vm.push_root(reflect);
    let r_fn = vm.push_root(construct_fn);
    let res = vm.call_value(
        vm.root_at(r_fn),
        vm.root_at(r_reflect),
        &[vm.root_at(r_ctor), vm.root_at(r_arr)],
    );
    vm.pop_roots(r_ctor);
    res
}

pub(super) fn alloc_u8_array(vm: &mut Vm, bytes: Vec<u8>) -> Result<JsValue, JsValue> {
    let len = bytes.len();
    let ab = alloc_array_buffer_from_box(vm, bytes.into_boxed_slice())
        .map_err(|_| make_err(vm, "out of memory allocating ArrayBuffer"))?;
    let ta = alloc_typed_array_view(vm, TypedArrayKind::Uint8, ab, 0, len)
        .map_err(|_| make_err(vm, "out of memory allocating Uint8Array"))?;
    Ok(JsValue::from_object(ta))
}

pub(super) fn read_bytes_val(vm: &Vm, val: JsValue) -> Option<Vec<u8>> {
    let ptr = val.as_ptr()?;
    let kind = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const CellHeader)).kind() };
    match kind {
        Some(CellKind::TypedArray) => {
            let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
            if is_typed_array_detached(vm, ta) {
                return None;
            }
            unsafe {
                vm.heap.ept.resolve_subslice(
                    ta.ept_handle,
                    ibex_heap::EPT_KIND_BUFFER,
                    ta.byte_offset as usize,
                    ta.byte_len as usize,
                )
            }
            .map(|s| s.to_vec())
        }
        Some(CellKind::ArrayBuffer) => {
            let ab = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ArrayBufferCell) };
            unsafe {
                vm.heap.ept.resolve_subslice(
                    ab.ept_handle,
                    ibex_heap::EPT_KIND_BUFFER,
                    0,
                    ab.header.extra as usize,
                )
            }
            .map(|s| s.to_vec())
        }
        _ => None,
    }
}

pub(super) fn opt_str_prop(
    vm: &mut Vm,
    obj: JsValue,
    key: &str,
) -> Result<Option<String>, JsValue> {
    if !obj.is_object() {
        return Ok(None);
    }
    let atom = vm.roots.atoms.intern(key);
    let val = get_prop_by_atom(vm, obj, atom);
    if val.is_undefined() || val.is_null() {
        return Ok(None);
    }
    Ok(Some(to_string_val(vm, val)?))
}

pub(super) fn opt_usize_prop(vm: &mut Vm, obj: JsValue, key: &str) -> Option<usize> {
    if !obj.is_object() {
        return None;
    }
    let atom = vm.roots.atoms.intern(key);
    let val = get_prop_by_atom(vm, obj, atom);
    val.as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| n as usize)
}

pub(super) fn opt_bool_prop(vm: &mut Vm, obj: JsValue, key: &str) -> Option<bool> {
    if !obj.is_object() {
        return None;
    }
    let atom = vm.roots.atoms.intern(key);
    let val = get_prop_by_atom(vm, obj, atom);
    val.as_bool()
}

pub(super) fn opt_str_array_prop(
    vm: &mut Vm,
    obj: JsValue,
    key: &str,
) -> Result<Vec<String>, JsValue> {
    if !obj.is_object() {
        return Ok(Vec::new());
    }
    let atom = vm.roots.atoms.intern(key);
    let val = get_prop_by_atom(vm, obj, atom);
    if !val.is_object() {
        return Ok(Vec::new());
    }
    let Some(ptr) = val.as_ptr() else {
        return Ok(Vec::new());
    };
    let r_arr = vm.push_root(val);
    let len = array_len(vm, ptr);
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let live = vm.root_at(r_arr).as_ptr().unwrap();
        let item = array_get(vm, live, i);
        if !item.is_undefined() && !item.is_null() {
            out.push(to_string_val(vm, item)?);
        }
    }
    vm.pop_roots(r_arr);
    Ok(out)
}

pub(super) fn extract_authority_from_origin(origin: &str) -> Option<String> {
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))?;
    let auth = rest.split('/').next()?.trim();
    if auth.is_empty() {
        None
    } else {
        Some(auth.to_ascii_lowercase())
    }
}

pub(super) fn url_host(hostname: &str) -> String {
    if hostname.contains(':') && !hostname.starts_with('[') {
        format!("[{hostname}]")
    } else {
        hostname.to_string()
    }
}

pub(super) fn build_security_policy(
    hostname: &str,
    bound_addr: SocketAddr,
    allow_any_origin: bool,
    extra_origins: &[String],
    extra_hosts: &[String],
) -> SecurityPolicy {
    let port = bound_addr.port();
    let mut allowed_hosts = HashSet::new();
    let mut allowed_origins = HashSet::new();

    let bound_host = match bound_addr.ip() {
        // The URL Standard (§3.6) writes mapped addresses in hex. Rust uses dotted decimal.
        IpAddr::V6(ip) if ip.to_ipv4_mapped().is_some() => {
            let [.., hi, lo] = ip.segments();
            format!("[::ffff:{hi:x}:{lo:x}]")
        }
        ip => url_host(&ip.to_string()),
    };
    let configured = url_host(hostname).to_ascii_lowercase();
    for host in ["127.0.0.1", "localhost", "[::1]", &configured, &bound_host] {
        let authority = format!("{host}:{port}");
        allowed_origins.insert(format!("http://{authority}"));
        allowed_hosts.insert(authority);
        if port == 80 {
            allowed_origins.insert(format!("http://{host}"));
            allowed_hosts.insert(host.to_owned());
        }
    }
    // Preserve the existing Host exceptions on 443. HTTP origins still need the port.
    if port == 443 {
        allowed_hosts.insert("127.0.0.1".into());
        allowed_hosts.insert("localhost".into());
        allowed_hosts.insert(hostname.to_ascii_lowercase());
    }

    for o in extra_origins {
        let norm = o.trim().trim_end_matches('/').to_ascii_lowercase();
        if !norm.is_empty() {
            if let Some(auth) = extract_authority_from_origin(&norm) {
                allowed_hosts.insert(auth);
            }
            allowed_origins.insert(norm);
        }
    }
    for h in extra_hosts {
        let norm = h.trim().to_ascii_lowercase();
        if !norm.is_empty() {
            allowed_hosts.insert(norm);
        }
    }

    SecurityPolicy {
        allow_any_origin,
        allowed_hosts,
        allowed_origins,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(hostname: &str, bound: &str) -> SecurityPolicy {
        build_security_policy(hostname, bound.parse().unwrap(), false, &[], &[])
    }

    fn check_http(policy: &SecurityPolicy, host: &str, allowed: bool) {
        assert_eq!(policy.host_allowed(Some(host)), allowed, "Host {host}");
        let origin = format!("http://{host}");
        assert_eq!(
            policy.ws_origin_allowed(Some(&origin)),
            allowed,
            "Origin {origin}"
        );
    }

    #[test]
    fn a_server_accepts_only_its_own_address_as_clients_write_it() {
        let ipv6 = policy("fd00::1", "[fd00::1]:8080");
        check_http(&ipv6, "[fd00::1]:8080", true);
        for host in ["[fd00::1]", "[fd00::2]:8080", "localhost", "localhost:80"] {
            check_http(&ipv6, host, false);
        }
    }

    #[test]
    fn mapped_ipv6_accepts_the_literal_and_the_browser_spelling() {
        let mapped = policy("::ffff:127.0.0.1", "[::ffff:127.0.0.1]:8080");
        check_http(&mapped, "[::ffff:127.0.0.1]:8080", true);
        check_http(&mapped, "[::ffff:7f00:1]:8080", true);
        check_http(&mapped, "[::ffff:7f00:2]:8080", false);
    }

    #[test]
    fn http_accepts_an_omitted_port_on_80() {
        let default_port = policy("video.example", "[fd00::1]:80");
        for host in [
            "localhost",
            "127.0.0.1",
            "[::1]",
            "video.example",
            "[fd00::1]",
            "[fd00::1]:80",
        ] {
            check_http(&default_port, host, true);
            let https = format!("https://{host}");
            assert!(!default_port.ws_origin_allowed(Some(&https)), "{https}");
        }
        for host in ["evil.example", "localhost:8080"] {
            check_http(&default_port, host, false);
        }
    }

    #[test]
    fn port_443_keeps_host_exceptions_separate_from_http_origins() {
        let policy = policy("video.example", "[fd00::1]:443");
        check_http(&policy, "[fd00::1]:443", true);
        check_http(&policy, "[fd00::1]", false);
        check_http(&policy, "[::1]", false);
        for host in ["localhost", "127.0.0.1", "video.example"] {
            assert!(policy.host_allowed(Some(host)), "{host}");
            let origin = format!("http://{host}");
            assert!(!policy.ws_origin_allowed(Some(&origin)), "{origin}");
        }
    }
}
