use super::*;
use crate::{MutationsId, ResourceSource};

/// The sole-copy policy carried by an account origin envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountPartition {
    policy: u8,
}

impl AccountPartition {
    /// Seal the account's origin at sign-out.
    pub fn keep_sealed() -> Self {
        Self {
            policy: ACCOUNT_POLICY_KEEP_SEALED,
        }
    }

    fn validate(self, plan: &CollectionPlan) -> Result<(), Error> {
        let decl = plan.declaration();
        if decl.authority != ORIGIN || decl.served.is_some() {
            return Err(named(&decl.name, Refusal::Authority));
        }
        if self != Self::keep_sealed() {
            return Err(named(&decl.name, Refusal::AccountPolicy));
        }
        let inner = plan.plan();
        for row in &inner.fetches {
            let name = inner.str(inner.sources[row.source.0 as usize].name);
            if crate::is_account_source(name) {
                return Err(named(&decl.name, Refusal::AccountFetch(name.into())));
            }
        }
        let mut found = false;
        for row in &inner.resources {
            if inner.str(row.source) != "exactAccount" {
                continue;
            }
            found = true;
            let ty = inner.type_(row.ty);
            if ty.kind != TypeKind::Record
                || ty.fields.len == 0
                || ty.fields.iter().any(|id| {
                    let field = inner.field(id);
                    crate::account_field(inner.str(field.name)) != Some(inner.type_(field.ty).kind)
                })
            {
                return Err(named(&decl.name, Refusal::AccountProjection));
            }
        }
        if !found {
            return Err(named(&decl.name, Refusal::AccountSource));
        }
        Ok(())
    }
}

/// Work recorded during the account encoder's production call.
#[cfg(feature = "account-work")]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AccountFrameWork {
    /// Inner encodes attempted with this compilation's write sites.
    pub encodes: usize,
    /// Number of length-prefixed payloads written.
    pub blocks: usize,
    /// Total visits charged at the declaration's site-access boundary.
    pub site_visits: usize,
    /// Visits charged after encoding the ordinary inner origin.
    pub frame_site_visits: usize,
    /// Payload bytes copied to the outer frame.
    pub payload_bytes: usize,
    /// Total length of the frame written during lowering.
    pub bytes: usize,
}

/// A plan's answer to [`Plan::needs_account_classification`], computed when
/// first asked and kept: 0 not yet asked, 1 no, 2 yes.
#[derive(Debug, Default)]
pub(super) struct Classification {
    answer: core::sync::atomic::AtomicU8,
    /// Development only: how many times the answer was computed.
    #[cfg(debug_assertions)]
    computed: core::sync::atomic::AtomicUsize,
}

impl CollectionPlan {
    /// Whether the inner plan's resources need account classification
    /// ([`Plan::needs_account_classification`]), computed once for this
    /// admitted plan: each check of it reads the same answer, and a
    /// replacement plan is admitted anew.
    pub fn needs_account_classification(&self) -> bool {
        use core::sync::atomic::Ordering::Relaxed;
        let known = &self.classification;
        match known.answer.load(Relaxed) {
            0 => {
                #[cfg(debug_assertions)]
                known.computed.fetch_add(1, Relaxed);
                let needs = self.plan.needs_account_classification();
                known.answer.store(1 + u8::from(needs), Relaxed);
                needs
            }
            answer => answer == 2,
        }
    }

    /// Development only: how many times [`Self::needs_account_classification`]
    /// computed its answer.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn classifications(&self) -> usize {
        self.classification
            .computed
            .load(core::sync::atomic::Ordering::Relaxed)
    }

    /// Wrap an origin plan in its selected account policy.
    pub fn from_plan_account(
        plan: Plan,
        declaration: Declaration,
        partition: &AccountPartition,
    ) -> Result<(Self, Vec<u8>), Error> {
        let (mut plan, origin) = Self::from_plan(plan, declaration)?;
        #[cfg(feature = "account-work")]
        let inner = plan.declaration().sites.visits();
        partition.validate(&plan)?;
        plan.account = Some(*partition);
        let mut settings = Writer::with_capacity(8);
        partition.write_fields(&mut settings);
        let settings = settings.into_vec();
        let mut frame = Writer::with_capacity(20 + settings.len() + origin.len());
        frame.bytes(MAGIC);
        frame.u64(ACCOUNT_ORIGIN_DIGEST);
        let blocks = [settings, origin];
        for index in ACCOUNT_BLOCK_ORDER {
            let part = &blocks[index];
            frame.u32(account_length(&plan, part.len())?);
            frame.bytes(part);
            #[cfg(feature = "account-work")]
            {
                plan.account_work.blocks += 1;
                plan.account_work.payload_bytes += part.len();
            }
        }
        let bytes = frame.into_vec();
        #[cfg(feature = "account-work")]
        {
            let after = plan.declaration().sites.visits();
            plan.account_work.frame_site_visits = after - inner;
            plan.account_work.bytes = bytes.len();
        }
        Ok((plan, bytes))
    }

    /// The work recorded during lowering, retained after finalization.
    #[cfg(feature = "account-work")]
    #[doc(hidden)]
    pub fn account_frame_work(&self) -> AccountFrameWork {
        let sites = &self.declaration().sites;
        AccountFrameWork {
            encodes: sites.encodes(),
            site_visits: sites.visits(),
            ..self.account_work
        }
    }

    /// Open an account origin with its independently selected partition metadata.
    pub fn decode_account(
        bytes: &[u8],
        admission: Admission,
        read: fn(&[u8], Admission) -> Result<Self, Error>,
    ) -> Result<(Self, AccountPartition), Error> {
        let (partition, origin) = account_parts(bytes)?;
        let mut plan = read(origin, admission)?;
        partition.validate(&plan)?;
        plan.account = Some(partition);
        Ok((plan, partition))
    }

    /// Open an account origin when framed as one; use the product's reader for other plans.
    pub fn decode_with_account(
        bytes: &[u8],
        admission: Admission,
        read: fn(&[u8], Admission) -> Result<Self, Error>,
    ) -> Result<Self, Error> {
        if bytes.get(4..12) == Some(&ACCOUNT_ORIGIN_DIGEST.to_le_bytes()) {
            Self::decode_account(bytes, admission, read).map(|(plan, _)| plan)
        } else {
            read(bytes, admission)
        }
    }
}

impl Plan {
    /// Whether a resource can depend on an account answer, an account send
    /// or a credentialed fetch.
    pub fn needs_account_classification(&self) -> bool {
        !self.resources.is_empty()
            && (self.account_call().is_some() || self.credentialed_fetches().next().is_some())
    }

    /// The answer boundary in resource order, or an empty vector when no
    /// resource is account-scoped.
    pub fn resource_sources(&self) -> Vec<ResourceSource> {
        if self.resources.is_empty() {
            return Vec::new();
        }
        let mut credentialed: Vec<&str> = self.credentialed_fetches().collect();
        if credentialed.is_empty() && self.account_call().is_none() {
            return Vec::new();
        }
        credentialed.sort_unstable();
        credentialed.dedup();
        self.classify_account_resources(&credentialed)
    }

    fn credentialed_fetches(&self) -> impl Iterator<Item = &str> {
        self.fetches
            .iter()
            .filter(|row| {
                self.fetch_parts(row.headers).any(|(name, value)| {
                    name.eq_ignore_ascii_case("authorization")
                        || name.eq_ignore_ascii_case("cookie")
                        || value.contains("{secret:")
                })
            })
            .map(|row| self.str(self.sources[row.source.0 as usize].name))
    }

    fn classify_account_resources(&self, credentialed: &[&str]) -> Vec<ResourceSource> {
        let is_credentialed =
            |name: &str| !credentialed.is_empty() && credentialed.binary_search(&name).is_ok();
        let mut sources: Vec<_> = self
            .resources
            .iter()
            .map(|row| {
                let name = self.str(row.source);
                match ResourceSource::unscoped(name) {
                    ResourceSource::Ordinary if crate::is_account_source(name) => {
                        ResourceSource::Account
                    }
                    ResourceSource::Ordinary if is_credentialed(name) => {
                        ResourceSource::CredentialedFetch
                    }
                    source => source,
                }
            })
            .collect();
        let mut scoped: Vec<_> = sources
            .iter()
            .enumerate()
            .filter_map(|(i, source)| source.account_scoped().then_some(i))
            .collect();

        // Follow reverse edges across resources, derives, slots and actions.
        // An action can carry a read through a local or use it to decide
        // whether to write or send, so all of that action's writes and reply
        // slots are candidates.
        let derives = sources.len();
        let slots = derives + self.derives.len();
        let actions = slots + self.slots.len();
        // Each region is one node: its subject, read where an item, a binding
        // or a position of its frame is read.
        let regions = actions + self.actions.len();
        let total_nodes = regions + self.regions.len();
        let mut scoped_nodes = vec![false; total_nodes - derives];
        let mut raw_edges: Vec<(u32, u32)> = Vec::new();
        let mut code_reader = self.code.reader();
        let reply = |m: u32| slots + self.mutation(MutationsId(m)).slot.0 as usize;
        for (i, row) in self.actions.iter().enumerate() {
            let bytes = code_reader.get(row.body).expect("validated code range");
            let mut reader = Reader::new(&bytes);
            let mut visits = 0;
            while !reader.is_empty() {
                let pc = reader.position();
                let Some((op, _)) = instruction(&mut reader, &mut visits) else {
                    break;
                };
                if op != Opcode::Send {
                    continue;
                }
                let slot = reply(word(&bytes, pc + 1));
                raw_edges.push(((actions + i) as u32, slot as u32));
                // The host's reply is account data whatever the arguments read.
                let name = self.str(StrId(word(&bytes, pc + 5)));
                if (crate::is_account_source(name) || is_credentialed(name))
                    && !core::mem::replace(&mut scoped_nodes[slot - derives], true)
                {
                    scoped.push(slot);
                }
            }
        }
        if scoped.is_empty() {
            return Vec::new();
        }
        // A code unit owned by an arm reads the frames of the regions around
        // it: an item, a binding or a position `depth` frames out is a read of
        // that region's node. Each unit is scanned once.
        let mut edges = |dependent: usize, code, owner: Option<crate::ArmsId>| {
            let bytes = code_reader.get(code).expect("validated code range");
            let mut reader = Reader::new(&bytes);
            let mut visits = 0;
            while !reader.is_empty() {
                let pc = reader.position();
                let Some((op, _)) = instruction(&mut reader, &mut visits) else {
                    break;
                };
                let read = match (op, op.operands()) {
                    (Opcode::Refresh | Opcode::MoreResource | Opcode::RetryResource, _) => continue,
                    (_, [Operand::Idx("resources")]) => word(&bytes, pc + 1) as usize,
                    (_, [Operand::Idx("derives")]) => derives + word(&bytes, pc + 1) as usize,
                    (Opcode::LoadSlot, _) => slots + word(&bytes, pc + 1) as usize,
                    (_, [Operand::Idx("mutations")]) => reply(word(&bytes, pc + 1)),
                    (Opcode::LoadItem | Opcode::LoadBound | Opcode::LoadIndex, _) => {
                        let mut arm = owner;
                        for _ in 0..u16::from_le_bytes([bytes[pc + 1], bytes[pc + 2]]) {
                            arm = arm.and_then(|arm| self.region(self.arm(arm).region).arm);
                        }
                        match arm {
                            Some(arm) => regions + self.arm(arm).region.0 as usize,
                            None => continue,
                        }
                    }
                    _ => continue,
                };
                raw_edges.push((read as u32, dependent as u32));
            }
        };
        for (i, row) in self.regions.iter().enumerate() {
            edges(regions + i, row.subject, row.arm);
        }
        for (i, row) in self.resources.iter().enumerate() {
            for arg in row
                .args
                .iter()
                .chain(row.gate.iter())
                .chain(row.each.iter())
            {
                edges(i, self.arg(arg).expr, None);
            }
        }
        for pages in &self.resource_pages {
            let i = pages.resource.0 as usize;
            edges(i, pages.query_key_expr, None);
            edges(i, pages.next_expr, None);
        }
        for (i, row) in self.derives.iter().enumerate() {
            edges(derives + i, row.body, row.owner);
        }
        for (i, row) in self.slots.iter().enumerate() {
            edges(slots + i, row.init, row.owner);
        }
        for (i, row) in self.actions.iter().enumerate() {
            edges(actions + i, row.body, None);
        }
        // A handler's arguments are its action's parameters.
        for node in self.nodes.iter() {
            for handler in node.handlers.iter() {
                let handler = self.handler(handler);
                for arg in handler.args.iter() {
                    edges(
                        actions + handler.action.0 as usize,
                        self.arg(arg).expr,
                        node.arm,
                    );
                }
            }
        }
        // A task's gate and key decide when its action runs, and a
        // sequence's gate, key and playback decide when `ended` runs.
        for row in self.timers.iter() {
            let action = actions + row.action.0 as usize;
            if row.gated {
                edges(action, row.gate, None);
            }
            if row.keyed {
                edges(action, row.key, None);
            }
        }
        #[cfg(not(exact_literal_timers))]
        for row in &self.timer_delays {
            edges(
                actions + self.timer(row.timer).action.0 as usize,
                row.delay,
                None,
            );
        }
        for row in self.sequences.iter() {
            let Some(ended) = row.ended else {
                continue;
            };
            let action = actions + ended.0 as usize;
            if row.gated {
                edges(action, row.gate, None);
            }
            if row.keyed {
                edges(action, row.key, None);
            }
            for code in [
                row.tracks,
                row.bpm,
                row.from,
                row.count_in,
                row.clock,
                row.clock_out,
            ] {
                edges(action, code, None);
            }
        }
        for (i, row) in self.actions.iter().enumerate() {
            let src = (actions + i) as u32;
            raw_edges.extend(
                row.writes
                    .iter()
                    .map(|write| (src, (slots + self.write(write).slot.0 as usize) as u32)),
            );
        }
        for row in self.mutations.iter() {
            if let Some(then) = row.then {
                raw_edges.push((
                    (slots + row.slot.0 as usize) as u32,
                    (actions + then.0 as usize) as u32,
                ));
            }
        }
        for (i, row) in self.resources.iter().enumerate() {
            if let Some(placeholder) = row.placeholder {
                raw_edges.push((placeholder.0, i as u32));
            }
        }
        // Count into the end offsets, then fill backwards so the same offsets
        // give each node's start and its dependents keep their encounter order.
        let mut offsets = vec![0usize; total_nodes + 1];
        for &(src, _) in &raw_edges {
            offsets[src as usize] += 1;
        }
        for i in 1..=total_nodes {
            offsets[i] += offsets[i - 1];
        }
        let mut targets = vec![0u32; raw_edges.len()];
        for (src, dst) in raw_edges.into_iter().rev() {
            let start = &mut offsets[src as usize];
            *start -= 1;
            targets[*start] = dst;
        }
        while let Some(row) = scoped.pop() {
            let start = offsets[row];
            let end = offsets[row + 1];
            for &dst in &targets[start..end] {
                let i = dst as usize;
                if let Some(source) = sources.get_mut(i) {
                    if !source.account_scoped() {
                        *source = ResourceSource::AccountDependent {
                            host_owned: source.host_owned(),
                        };
                        scoped.push(i);
                    }
                } else if !core::mem::replace(&mut scoped_nodes[i - derives], true) {
                    scoped.push(i);
                }
            }
        }
        sources
    }

    fn account_resource(&self) -> Option<&str> {
        self.resources
            .iter()
            .map(|row| self.str(row.source))
            .find(|name| crate::is_account_source(name))
    }

    /// The first host account source reached by a resource or executable send.
    pub fn account_call(&self) -> Option<&str> {
        let mut found = self.account_resource();
        // Every Send names its source by an interned string ID.
        if found.is_none()
            && !self.mutations.is_empty()
            && self.strings.iter().any(crate::is_account_source)
        {
            let mut code_reader = self.code.reader();
            self.each_code(&mut |code| {
                if found.is_some() {
                    return;
                }
                let bytes = code_reader.get(code).expect("validated code range");
                let mut reader = Reader::new(&bytes);
                let mut visits = 0;
                while !reader.is_empty() {
                    let pc = reader.position();
                    let Some((op, _)) = instruction(&mut reader, &mut visits) else {
                        break;
                    };
                    if op == Opcode::Send {
                        let name = self.str(StrId(word(&bytes, pc + 5)));
                        if crate::is_account_source(name) {
                            found = Some(name);
                            break;
                        }
                    }
                }
            });
        }
        found
    }
}

fn account_length(plan: &CollectionPlan, len: usize) -> Result<u32, Error> {
    u32::try_from(len).map_err(|_| named(&plan.declaration.name, Refusal::TooLarge))
}

fn account_parts(bytes: &[u8]) -> Result<(AccountPartition, &[u8]), Error> {
    let mut frame = Reader::new(bytes);
    if frame.bytes(4)? != MAGIC {
        return Err(PlanError::BadMagic.into());
    }
    let digest = frame.u64()?;
    if digest != ACCOUNT_ORIGIN_DIGEST {
        return Err(PlanError::FormatDigestMismatch {
            expected: ACCOUNT_ORIGIN_DIGEST,
            actual: digest,
        }
        .into());
    }
    let mut settings = None;
    let mut origin = &[][..];
    for index in ACCOUNT_BLOCK_ORDER {
        let len = frame.u32()? as usize;
        let part = frame.bytes(len)?;
        if index == 0 {
            let mut reader = Reader::new(part);
            settings = Some(AccountPartition::read_fields(&mut reader)?);
            if !reader.is_empty() {
                return Err(PlanError::TrailingBytes(reader.remaining()).into());
            }
        } else {
            origin = part;
        }
    }
    if !frame.is_empty() {
        return Err(PlanError::TrailingBytes(frame.remaining()).into());
    }
    Ok((
        settings.expect("the table names one settings block"),
        origin,
    ))
}

include!(concat!(env!("OUT_DIR"), "/account_collection.rs"));
