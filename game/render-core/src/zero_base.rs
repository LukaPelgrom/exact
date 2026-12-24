//! Zero-`first_instance` fallback for GPUs that do not grant
//! `Capabilities::BASE_INSTANCE` (such as Xcode's iOS Simulator Apple1/Apple2
//! Metal device, LLP 1221.000 D4.2).
//!
//! When disabled (every physical Apple GPU, Vulkan, and WebGPU device), this
//! module does zero work and emits zero commands. When enabled, each nonzero
//! instance span `(start, end)` is copied to a 256-byte-aligned slice of a
//! scratch `exact_order` buffer before the render passes begin and bound as
//! group 0 for that span so every draw uses `first_instance = 0`.

use crate::frame::{can_sort, whole, Plan, ScheduledPass, Writer};
use crate::poses;
use crate::records;
use crate::renderer::Slot;
use exact_gpu_device::{
    BindGroup, Binding, BindingResource, Buffer, BufferUsage, Command, Handle, Kind,
};

const ALIGN: usize = 256;

type Key = (usize, u32, u32);
type PrepareFn =
    fn(&mut super::Gpu, &mut Writer, &[Slot], &[Vec<Plan>], usize, Option<&[ScheduledPass]>);

// Keep the lookup out of games that never enable the fallback.
pub(crate) struct Hooks {
    pub(crate) prepare: PrepareFn,
    find: fn(&ZeroBase, Key) -> Option<Handle<BindGroup>>,
}

#[derive(Default)]
pub(crate) struct ZeroBase {
    pub(crate) hooks: Option<&'static Hooks>,
    scratch: Option<(Handle<Buffer>, u64)>,
    groups: Vec<(Key, Handle<BindGroup>)>,
}

impl ZeroBase {
    pub(crate) fn for_target() -> Self {
        let mut base = Self::default();
        base.set_enabled(cfg!(target_abi = "sim"));
        base
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.hooks = enabled.then_some(&Hooks {
            prepare: super::Gpu::prepare_zero_base,
            find: |base, key| {
                let i = base.groups.binary_search_by_key(&key, |g| g.0).ok()?;
                Some(base.groups[i].1)
            },
        });
    }

    pub(crate) fn find(&self, producer: usize, start: u32, end: u32) -> Option<Handle<BindGroup>> {
        (self.hooks?.find)(self, (producer, start, end))
    }

    pub(crate) fn release_groups(&mut self, w: &mut Writer) {
        for (_, group) in self.groups.drain(..) {
            w.destroy(Kind::BindGroup, group);
        }
    }

    pub(crate) fn has_groups(&self) -> bool {
        !self.groups.is_empty()
    }
}

impl super::Gpu {
    pub(crate) fn prepare_zero_base(
        &mut self,
        w: &mut Writer,
        slots: &[Slot],
        planned: &[Vec<Plan>],
        now: usize,
        blended: Option<&[ScheduledPass]>,
    ) {
        self.zero_base.release_groups(w);
        let mut needed = Vec::new();
        for (n, plans) in planned.iter().enumerate() {
            let sorted = blended.is_some_and(|passes| can_sort(&passes[n], plans));
            for plan in plans {
                for batch in &plan.batches {
                    for &(start, end) in &batch.spans {
                        if sorted && batch.deferred {
                            needed.extend((start.max(1)..end).map(|i| (plan.producer, i, i + 1)));
                        } else if start > 0 && start < end {
                            needed.push((plan.producer, start, end));
                        }
                    }
                }
            }
        }
        needed.sort_unstable();
        needed.dedup();
        if needed.is_empty() {
            return;
        }
        let mut data: Vec<u8> = Vec::new();
        let mut ranges = Vec::with_capacity(needed.len());
        for (producer, start, end) in needed {
            let offset = (data.len() + (ALIGN - 1)) & !(ALIGN - 1);
            data.resize(offset, 0);
            let bytes = slots[producer].store.order.bytes(start, end);
            data.extend_from_slice(bytes);
            ranges.push(((producer, start, end), offset as u64, bytes.len() as u64));
        }
        let want_bytes = (data.len().max(ALIGN)).next_power_of_two() as u64;
        let scratch = match self.zero_base.scratch {
            Some((buf, cap)) if cap >= want_bytes => buf,
            old => {
                if let Some((buf, _)) = old {
                    w.destroy(Kind::Buffer, buf);
                }
                let buf = self.buffer(w, want_bytes, BufferUsage::STORAGE);
                self.zero_base.scratch = Some((buf, want_bytes));
                buf
            }
        };
        w.write(scratch, 0, &data);
        let (layout, globals, pose, pose_bytes) = {
            let base = self.base.as_ref().expect("prepared");
            let pose = base.pose.expect("prepared");
            let pose_bytes = (base.capacity.0 + base.capacity.1) as u64 * poses::POSE_BYTES as u64;
            (base.layout, base.globals, pose, pose_bytes)
        };
        for (key, offset, len) in ranges {
            let b0 = self.made[key.0].buffers[0].expect("prepared");
            let records_bytes = records::RECORD_BYTES as u64 * b0.1 as u64;
            let group = self.handle();
            let entries = vec![
                whole(0, globals, self.globals_bytes),
                whole(1, pose[now ^ 1], pose_bytes),
                whole(2, pose[now], pose_bytes),
                whole(3, b0.0, records_bytes),
                Binding {
                    binding: 4,
                    resource: BindingResource::Buffer(scratch, offset, len),
                },
            ];
            w.push(Command::CreateBindGroup(group, layout, entries));
            self.zero_base.groups.push((key, group));
        }
    }
}
