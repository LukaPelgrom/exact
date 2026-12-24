//! The program-unique name of each declaration, and the names a file does not see.

use super::*;

impl Loader<'_, '_> {
    /// Each unit's own declarations, by namespace and name, to their
    /// program-unique names: the declared name when no earlier file (the root
    /// first, then depth-first `use` order) has it in that namespace, else
    /// `{name}__{file stem}`, numbered until unique. One file's two
    /// declarations of a name keep it, so the passes that refuse that refuse it.
    pub(super) fn unique_names(&self) -> Vec<HashMap<(Kind, String), String>> {
        // Note: `self.vars()` may rewrite `var(...)` in place before `unique_names()`, so
        // use the cached raw summary when no var/motion rewrites occurred, otherwise compute
        // directly from `&unit.file` (single read-only pass, zero File clones).
        let use_cached = self.vars.is_none() && self.motion.is_empty();
        let summaries: Vec<std::borrow::Cow<'_, contract_syntax::scope::FileRefSummary>> = self
            .units
            .iter()
            .map(|unit| {
                if use_cached {
                    if let Some(s) = &unit.summary {
                        return std::borrow::Cow::Borrowed(s.as_ref());
                    }
                }
                std::borrow::Cow::Owned(contract_syntax::scope::summary(&unit.file))
            })
            .collect();
        let owned_summaries: Vec<contract_syntax::scope::FileRefSummary> =
            summaries.iter().map(|s| s.as_ref().clone()).collect();
        let mut taken: HashSet<(Kind, String)> = self
            .data_sources_from(&owned_summaries)
            .into_iter()
            .map(|name| (Kind::Call, name))
            .collect();
        // Each file's local bindings: another file's `fn` or shape of one of
        // these names is renamed, or the binding's calls would reach it. A
        // members block's are its listing file's (LLP 1091.002 D4).
        let listed = self.listed_by();
        let (bound, in_blocks) = self.bindings_by_file_from(&owned_summaries);
        // Collision checks need only the files that bind this spelling.
        let by_name = |files: &[&HashSet<String>]| {
            let mut by: HashMap<String, Vec<usize>> = HashMap::new();
            for (file, names) in files.iter().enumerate() {
                for name in *names {
                    by.entry(name.clone()).or_default().push(file);
                }
            }
            by
        };
        let (bound_by, in_blocks_by) = (by_name(&bound), by_name(&in_blocks));
        let called: Vec<&HashSet<String>> = owned_summaries.iter().map(|s| &s.called).collect();
        self.units
            .iter()
            .enumerate()
            .map(|(index, unit)| {
                let stem: String = self.sources.paths[index]
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("file")
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                let mut own = HashMap::new();
                for (kind, name) in declarations(&unit.file) {
                    let key = (kind, name.to_owned());
                    if own.contains_key(&key) {
                        continue;
                    }
                    let mut unique = name.to_owned();
                    let mut n = 1;
                    // A used file's shape named like a roster function is
                    // renamed, or every file's call of the roster function
                    // would construct it.
                    // A name the compiler answers (`length`, `path`, …) that
                    // another file calls without declaring or naming it: this
                    // file's declaration would capture that call.
                    let captures = |name: &str| {
                        compiler_call(name)
                            && self.units.iter().enumerate().any(|(other, unit)| {
                                other != index
                                    && called[other].contains(name)
                                    // Named by a use of a callable: a shape or `fn`
                                    // the used file declares (a style of the name
                                    // is not one).
                                    && !unit.file.uses.iter().zip(&unit.targets).any(|(u, &t)| {
                                        u.names.iter().any(|n| {
                                            n.local() == name
                                                && declarations(&self.units[t].file).any(
                                                    |(kind, d)| kind == Kind::Call && d == n.name,
                                                )
                                        })
                                    })
                                    && !unit.file.fns.iter().any(|f| f.name == name)
                                    && !unit.file.shapes.iter().any(|s| s.name == name)
                            })
                    };
                    // A shape named `action` would be what every other file's bare
                    // `action` type reads (the checker prefers a shape).
                    let roster = |name: &str| {
                        kind == Kind::Call
                            // An intrinsic's spelling: a `fn` of it is never
                            // what a call of the name reads, so one imported
                            // under another name must not take it back.
                            && (name == "action"
                                || STATUS_CALLS.contains(&name)
                                // A shape spelled `path`: its constructor is
                                // the router's `path()` under any alias.
                                || (name == "path"
                                    && unit.file.shapes.iter().any(|s| s.name == name))
                                || (index > 0 && exact_plan::Stdlib::from_name(name).is_some())
                                || captures(name)
                                || bound_by
                                    .get(name)
                                    .is_some_and(|files| files.iter().any(|&other| other != index))
                                || in_blocks_by.get(name).is_some_and(|files| {
                                    files.iter().any(|&other| listed[other] != Some(index))
                                }))
                    };
                    // A generated name is no binding's in any file either, or
                    // the binding's calls (in its own file too) would reach it.
                    let bound_anywhere = |unique: &str| {
                        unique != name
                            && (bound_by.contains_key(unique) || in_blocks_by.contains_key(unique))
                    };
                    while taken.contains(&(kind, unique.clone()))
                        || roster(&unique)
                        || bound_anywhere(&unique)
                    {
                        n += 1;
                        unique = if n == 2 {
                            format!("{name}__{stem}")
                        } else {
                            format!("{name}__{stem}_{}", n - 1)
                        };
                    }
                    taken.insert((kind, unique.clone()));
                    own.insert(key, unique);
                }
                own
            })
            .collect()
    }

    /// Every declared name, by namespace, to the first unit that declares it
    /// and that unit's path, for refusing a name a file does not see — the
    /// generated ones too, so `Helper__ui` is no way around a `use`.
    pub(super) fn declared_elsewhere(
        &self,
        unique: &[HashMap<(Kind, String), String>],
    ) -> HashMap<(Kind, String), Elsewhere> {
        let mut declaring: HashMap<(Kind, &str), Vec<usize>> = HashMap::new();
        for (index, own) in unique.iter().enumerate() {
            for (kind, declared) in own.keys() {
                declaring.entry((*kind, declared)).or_default().push(index);
            }
        }
        let mut out = HashMap::new();
        for (index, unit) in self.units.iter().enumerate() {
            let file = self.shown(index);
            let at = |kind: Kind, declared: &str| Elsewhere {
                file: file.clone(),
                unit: index,
                declared: declared.to_owned(),
                declaring: declaring
                    .get(&(kind, declared))
                    .cloned()
                    .unwrap_or_default(),
            };
            for (kind, name) in declarations(&unit.file) {
                out.entry((kind, name.to_owned()))
                    .or_insert_with(|| at(kind, name));
            }
            for ((kind, declared), generated) in &unique[index] {
                out.entry((*kind, generated.clone()))
                    .or_insert_with(|| at(*kind, declared));
            }
        }
        out
    }
}
