//! What the tab panels' link reads of kept rows and renders again in them (LLP 1190 C4).

use super::*;

/// The tab panels' link reads and extends kept rows through these (LLP 1190 C4). They read
/// and write fields and call public entries alone, so a product without the link compiles
/// the rows as without them.
impl Rows {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn turn_nested(
        &self,
        program: &Program<'_>,
        p: &Plan,
        turn: &mut Turn<'_>,
        scope: &mut dyn Scope,
        changed: &BTreeSet<usize>,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        id: &str,
        patch: &mut Patch,
    ) -> Result<bool, Failure> {
        let kept = &self.kept[self.position(id)];
        let mut whole = false;
        for (k, n) in kept.nested.iter().enumerate() {
            // Each nested region turns with the writes under it alone, and one that neither a
            // write nor a change reaches stays as it is.
            let writes: LocalWrites<Value> = writes
                .iter()
                .filter(|(addr, _)| {
                    addr.strip_prefix(n.rows.path.as_str())
                        .is_some_and(|t| t.starts_with(':'))
                })
                .map(|(addr, write)| (addr.clone(), write.clone()))
                .collect();
            if writes.is_empty() && !n.rows.reads_any(changed.iter()) {
                continue;
            }
            let Some(parent) = n.parent else {
                whole = true;
                break;
            };
            // The windows before this nested region are charged first, while the windows
            // its turn may close still hold their charges: a crossing there is decided by a
            // whole render, which visits every window as the turn leaves it.
            if let Some(hook) = program.hook {
                if hook.borrow().before_kept(p, parent, scope, turn).is_err() {
                    whole = true;
                    break;
                }
            }
            match exact_core_regions::template::within(&n.frames, scope, |scope| {
                let enclosing = program.window_frames(&n.frames);
                let program = Program {
                    enclosing: &enclosing,
                    ..*program
                };
                n.rows
                    .turn(&program, p, turn, parent, scope, changed, previous, &writes)
            })? {
                Some(nested) => {
                    #[cfg(test)]
                    {
                        patch.rendered += nested.rendered;
                    }
                    patch.nested.push((id.to_owned(), k, nested));
                }
                None => {
                    whole = true;
                    break;
                }
            }
        }
        if whole {
            let mut kept_nested = Vec::new();
            for entry in patch.nested.drain(..) {
                if entry.0 == id {
                    collect_dropped(&entry.2, &mut patch.dropped);
                } else {
                    kept_nested.push(entry);
                }
            }
            patch.nested = kept_nested;
        }
        Ok(!whole)
    }

    /// The occurrences' identities in order: the patch's order where it changes it.
    #[inline]
    pub(crate) fn identities<'a>(&'a self, patch: Option<&'a Patch>) -> Vec<&'a str> {
        if let Some(run_patch) = patch.and_then(|p| p.runs.as_ref()) {
            return run_patch.identities(&self.kept);
        }
        match patch.and_then(|p| p.order.as_ref()) {
            Some(order) => order.iter().map(|id| &**id).collect(),
            None => self.kept.iter().map(|k| &*k.identity).collect(),
        }
    }

    /// The frame address of the occurrence `identity`, under which its rows' sites are.
    #[inline]
    pub(crate) fn address(&self, identity: &str) -> String {
        prefix(&self.path, identity)
    }

    fn patched_position(&self, patch: &Patch, id: &str) -> Option<usize> {
        match (&patch.runs, &patch.order) {
            (Some(runs), _) => runs.index_of(id, &self.at),
            (_, Some(order)) => order.iter().position(|key| &**key == id),
            _ => self.at.get(id).copied(),
        }
    }

    pub(super) fn panel_owner<'a>(&self, patch: &Patch, site: &'a str) -> Option<&'a str> {
        let (id, tail) = owner(&self.path, site)?;
        (!tail.is_empty() && self.patched_position(patch, id).is_some()).then_some(id)
    }

    /// Render the occurrences `ids` again after `patch`, each where the patch leaves it,
    /// and update their rows in place: `Ok(false)` where one is gone or its rows differ in
    /// number or key from those placed, and the region renders whole. A tab panel the
    /// selection makes is made this way, so its turn renders its own occurrence alone. An
    /// occurrence keeps the regions nested in it as its first render does.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn remake(
        &self,
        patch: &mut Patch,
        program: &Program<'_>,
        p: &Plan,
        turn: &mut Turn<'_>,
        parent: SlotId,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        ids: &[String],
    ) -> Result<bool, Failure> {
        let (mut edits, mut fresh, mut gone, mut done) =
            (Vec::new(), Instances::default(), Vec::new(), Vec::new());
        for id in ids {
            let index = self.patched_position(patch, id);
            let at_patch = patch.kept.iter().position(|(i, _)| &**i == id);
            let kept = match at_patch {
                Some(at) => patch.kept[at].1.as_ref(),
                None => self.get(id),
            };
            let (Some(index), Some(kept)) = (index, kept) else {
                return Ok(false);
            };
            if let Some(hook) = program.hook {
                let mut bytes = kept.bytes;
                for (_, k, nested) in patch.nested.iter().filter(|(owner, ..)| owner == id) {
                    bytes = bytes - kept.nested[*k].rows.bytes + nested.bytes;
                }
                hook.borrow().release_outer(bytes);
            }
            let keyed = kept.keyed();
            let (r, nested) = program.render(
                p,
                (self.region, &self.path, &self.context),
                scope,
                previous,
                writes,
                &mut fresh,
                &keyed,
                index,
                self.nest,
            )?;
            turn.table_work().count(|c| {
                c.rows_rendered += r.nodes.len() as u64;
                c.bindings_run += rendered_fields(&r.nodes);
            });
            if !kept.same_keys(turn, parent, &r.nodes) {
                return Ok(false);
            }
            let slots = kept.slots.clone();
            for (&slot, node) in slots.iter().zip(r.nodes) {
                subtree(turn, slot, &mut gone);
                edits.push(Placed::Update { id: slot, node });
            }
            let made = Kept {
                identity: kept.identity.clone(),
                key: keyed.key,
                item: keyed.item,
                first_else: r.first_else,
                reads: alloc::rc::Rc::new(r.reads),
                key_bytes: keyed.bytes,
                own: keyed.own,
                bytes: r.bytes,
                slots,
                nested,
            };
            done.push((made, at_patch));
        }
        // A nested region's own turn is superseded by its occurrence's render.
        patch.nested.retain(|(id, ..)| !ids.contains(id));
        program.place(turn, parent, edits, previous, &mut fresh, &gone)?;
        let replaced: Vec<String> = ids.iter().map(|id| self.address(id)).collect();
        patch.live.patch(&replaced, &gone, fresh);
        patch.dropped.extend(gone);
        for address in replaced {
            if !patch.replaced.contains(&address) {
                patch.replaced.push(address);
            }
        }
        for (mut made, at) in done {
            nested_placed(turn, parent, &made.slots, &mut made.nested);
            match at {
                Some(at) => patch.kept[at].1 = Some(made),
                None => patch.kept.push((made.identity.clone(), Some(made))),
            }
        }
        self.charged(patch, &[])?;
        Ok(true)
    }

    /// The region kept at `path` inside `identity` and the patch that applies to it.
    #[inline]
    pub(crate) fn kept_under<'a>(
        &'a self,
        patch: Option<&'a Patch>,
        identity: &str,
        path: &str,
    ) -> Option<(&'a Rows, Option<&'a Patch>)> {
        let fresh = patch.and_then(|p| p.kept.iter().find(|(id, _)| &**id == identity));
        let kept = match fresh {
            Some((_, kept)) => kept.as_ref(),
            None => self.get(identity),
        }?;
        let k = kept.nested.iter().position(|n| n.rows.path == path)?;
        let turned = patch.filter(|_| fresh.is_none()).and_then(|p| {
            let turned = p
                .nested
                .iter()
                .find(|(id, at, _)| id == identity && *at == k);
            turned.map(|(_, _, patch)| patch)
        });
        Some((&kept.nested[k].rows, turned))
    }

    /// Make the panels at `sites` by rendering again, after `patch`, the innermost kept
    /// occurrence that holds each: one of a region kept inside an occurrence that stays,
    /// else one of the rows' own. `Ok(false)` where no occurrence holds a site, or
    /// [`Rows::remake`] answers so, and the region renders whole.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn remake_at(
        &self,
        patch: &mut Patch,
        program: &Program<'_>,
        p: &Plan,
        turn: &mut Turn<'_>,
        parent: SlotId,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        sites: &[String],
    ) -> Result<bool, Failure> {
        let mut own: Vec<String> = Vec::new();
        let mut inner: Vec<(String, usize, Vec<String>)> = Vec::new();
        for site in sites {
            let Some(id) = self.panel_owner(patch, site) else {
                return Ok(false);
            };
            let stays = !patch.kept.iter().any(|(k, _)| &**k == id);
            let kept = self.get(id).filter(|_| stays);
            let held = kept.and_then(|kept| {
                kept.nested.iter().position(|n| {
                    site.strip_prefix(n.rows.path.as_str())
                        .is_some_and(|t| t.starts_with(':'))
                })
            });
            match held {
                Some(k) => match inner.iter_mut().find(|(o, at, _)| o == id && *at == k) {
                    Some((_, _, sub)) => sub.push(site.clone()),
                    None => inner.push((id.to_owned(), k, vec![site.clone()])),
                },
                None => own.push(id.to_owned()),
            }
        }
        own.dedup();
        inner.retain(|(id, ..)| !own.contains(id));
        if !own.is_empty() {
            let made = self.remake(
                patch, program, p, turn, parent, scope, previous, writes, &own,
            )?;
            if !made {
                return Ok(false);
            }
        }
        for (id, k, mut sub_sites) in inner {
            sub_sites.dedup();
            let n = &self.kept[self.position(&id)].nested[k];
            let Some(at) = n.parent else {
                return Ok(false);
            };
            let turned = patch
                .nested
                .iter()
                .position(|(i, j, _)| *i == id && *j == k);
            let mut nested = match turned {
                Some(i) => patch.nested.remove(i).2,
                None => Patch {
                    bytes: n.rows.bytes,
                    ..Patch::default()
                },
            };
            let made = exact_core_regions::template::within(&n.frames, scope, |scope| {
                let enclosing = program.window_frames(&n.frames);
                let program = Program {
                    enclosing: &enclosing,
                    ..*program
                };
                n.rows.remake_at(
                    &mut nested,
                    &program,
                    p,
                    turn,
                    at,
                    scope,
                    previous,
                    writes,
                    &sub_sites,
                )
            })?;
            patch.nested.push((id, k, nested));
            if !made {
                return Ok(false);
            }
        }
        self.charged(patch, &[])?;
        Ok(true)
    }
}
