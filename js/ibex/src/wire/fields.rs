//! A defaulted field is present only on the reply itself. An ordinary
//! object can answer by shape without allocating a descriptor.
use super::{
    get_prop_checked, map_vm_exc, CellHeader, CellKind, JsValue, ReplyDecodeErr, RuntimeFault,
    Shape, Vm,
};
use ibex_vm::descriptor::{builtin_get_own_property_descriptor, read_own_prop_value};

pub(super) fn read(
    vm: &mut Vm,
    root: usize,
    atom: u32,
    field: &Shape,
) -> Result<JsValue, ReplyDecodeErr> {
    let object = vm.root_at(root);
    if !field.has_default() {
        return get_prop_checked(vm, object, atom);
    }
    let ptr = object.as_ptr().unwrap();
    let header = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if header.kind() == Some(CellKind::Object) {
        let Some(desc) = vm.shapes.lookup(header.extra, atom) else {
            return Ok(JsValue::UNDEFINED);
        };
        return read_own_prop_value(vm, object, ptr, desc).map_err(|exc| map_vm_exc(vm, exc));
    }
    // A proxy can run user code and move the receiver in either trap.
    let key = vm.get_atom_str_cell(atom).map_err(|_| {
        ReplyDecodeErr::Fault(RuntimeFault::MemoryLimitExceeded {
            limit_bytes: vm.heap.max_heap_bytes,
        })
    })?;
    let desc = builtin_get_own_property_descriptor(vm, vm.root_at(root), JsValue::from_string(key))
        .map_err(|exc| map_vm_exc(vm, exc))?;
    if desc.is_undefined() {
        return Ok(JsValue::UNDEFINED);
    }
    get_prop_checked(vm, vm.root_at(root), atom)
}
