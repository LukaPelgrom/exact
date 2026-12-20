//! Declared font tables and literal uses. @ref LLP 1019 D1.

use super::*;
use exact_plan::StackMemberKind;
use std::path::Component as PathComponent;

impl Lowerer<'_> {
    pub(super) fn declare_fonts(
        &mut self,
        file: &File,
        asset_root: Option<&Path>,
    ) -> Result<(), LowerError> {
        const GENERICS: &[(&str, u32)] = &[
            ("system-ui", 0),
            ("ui-sans-serif", 1),
            ("sans-serif", 2),
            ("ui-serif", 3),
            ("serif", 4),
            ("ui-monospace", 5),
            ("monospace", 6),
            ("ui-rounded", 7),
        ];
        self.font_stacks.extend(
            GENERICS
                .iter()
                .map(|(name, id)| ((*name).to_string(), StacksId(*id))),
        );
        let root = if file.fonts.is_empty() {
            None
        } else {
            let Some(root) = asset_root else {
                return err(
                    "lower-font-path",
                    "a font source is relative to its app directory; compile this source with `compile_path`",
                    file.fonts[0].span,
                );
            };
            Some(root.canonicalize().map_err(|e| LowerError {
                id: "lower-font-unreadable",
                message: format!("font asset root `{}` is unreadable: {e}", root.display()),
                span: file.fonts[0].span,
            })?)
        };
        for font in &file.fonts {
            if self
                .font_stacks
                .keys()
                .any(|name| name.eq_ignore_ascii_case(&font.name))
            {
                return err(
                    "lower-font-duplicate",
                    format!(
                        "font family `{}` is already declared or is a generic family",
                        font.name
                    ),
                    font.span,
                );
            }
            let mut seen = BTreeMap::new();
            let mut faces = Vec::new();
            let mut variable = Vec::new();
            for face in &font.faces {
                if seen.insert((face.weight, face.italic), ()).is_some() {
                    let weight = match face.weight {
                        Some([low, high]) if low == high => format!("weight {low}"),
                        Some([low, high]) => format!("weights {low} {high}"),
                        None => "its file's weights".into(),
                    };
                    return err(
                        "lower-font-face-duplicate",
                        format!(
                            "font `{}` declares {weight}{} twice",
                            font.name,
                            if face.italic { " italic" } else { "" }
                        ),
                        face.span,
                    );
                }
                let source = Path::new(&face.source);
                let lower = face.source.to_ascii_lowercase();
                if lower.ends_with(".woff2") {
                    return err(
                        "lower-font-format",
                        format!(
                            "`{}` is WOFF2. Declare the TTF or OTF file and the web build will encode it as WOFF2",
                            face.source
                        ),
                        face.span,
                    );
                }
                let extension = source
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(str::to_ascii_lowercase);
                if !matches!(extension.as_deref(), Some("ttf" | "otf")) {
                    return err(
                        "lower-font-format",
                        format!("`{}` is not a TTF or OTF source", face.source),
                        face.span,
                    );
                }
                if !exact_plan::is_portable_asset_path(&face.source) {
                    return err(
                        "lower-font-path",
                        format!(
                            "font source `{}` must be a portable local relative path",
                            face.source
                        ),
                        face.span,
                    );
                }
                if source.is_absolute()
                    || source.components().any(|c| {
                        matches!(
                            c,
                            PathComponent::ParentDir
                                | PathComponent::RootDir
                                | PathComponent::Prefix(_)
                        )
                    })
                {
                    return err(
                        "lower-font-path",
                        format!(
                            "font source `{}` must stay under the app directory",
                            face.source
                        ),
                        face.span,
                    );
                }
                if !matches!(
                    source.components().next(),
                    Some(PathComponent::Normal(first)) if first == "assets"
                ) {
                    return err(
                        "lower-font-path",
                        format!(
                            "font source `{}` must be under the app's `assets/` directory",
                            face.source
                        ),
                        face.span,
                    );
                }
                let root = root.as_ref().expect("fonts have an asset root");
                let full = root.join(source);
                let canonical = full.canonicalize().map_err(|e| LowerError {
                    id: "lower-font-unreadable",
                    message: format!("font source `{}` is unreadable: {e}", face.source),
                    span: face.span,
                })?;
                if !canonical.starts_with(root) || std::fs::File::open(&canonical).is_err() {
                    return err(
                        "lower-font-unreadable",
                        format!(
                            "font source `{}` is unreadable under the app directory",
                            face.source
                        ),
                        face.span,
                    );
                }
                // `@font-face`'s `auto` descriptors are the file's own
                // ranges: a static face is normal width at 400.
                let bytes = std::fs::read(&canonical).ok();
                if let Some(reads) = &mut self.cx.reads {
                    if let Some(bytes) = &bytes {
                        reads.assets.push(crate::cx::AssetRead::Local {
                            path: full.clone(),
                            resolved: canonical.clone(),
                            digest: crate::cx::digest(bytes),
                        });
                    } else {
                        // A failed read after a successful open says nothing about a later open.
                        self.cx.reads = None;
                    }
                }
                let axes = bytes
                    .map(|b| crate::font_axes::read(&b))
                    .unwrap_or_default();
                // An unread file is recorded with a length no file can have, so the
                // write check never trusts its faces.
                if face.weight.is_none() {
                    let m = std::fs::metadata(&canonical).ok();
                    self.font_files.push((
                        full.clone(),
                        canonical.clone(),
                        m.as_ref().map_or(u64::MAX, |m| m.len()),
                        m.and_then(|m| m.modified().ok()),
                    ));
                }
                let weight = face.weight.unwrap_or_else(|| {
                    axes.wght.map_or([400, 400], |[low, high]| {
                        [
                            low.round().clamp(1.0, 1000.0) as u16,
                            high.round().clamp(1.0, 1000.0) as u16,
                        ]
                    })
                });
                let stretch = axes.wdth.map_or([1000, 1000], |[low, high]| {
                    let tenths = |p: f32| (p * 10.0).round().clamp(1.0, u16::MAX as f32) as u16;
                    [tenths(low), tenths(high)]
                });
                faces.push(exact_plan::builder::Face {
                    source: face.source.as_str(),
                    weight,
                    stretch,
                    italic: face.italic,
                });
                variable.push(axes.wght.is_some());
            }
            join_pinned_weights(&mut faces, &variable);
            let family = self.b.font_family(&font.name, &faces);
            let stack = self
                .b
                .font_stack(&[(StackMemberKind::Family, Some(family))]);
            self.font_stacks.insert(font.name.clone(), stack);
            self.declared_fonts.insert(
                font.name.clone(),
                DeclaredFont {
                    stack,
                    faces: faces.iter().map(|f| (f.weight[1], f.italic)).collect(),
                },
            );
        }
        Ok(())
    }

    /// The declared families a node's `font-family` can name, for the face
    /// checks ([`font_use`]).
    pub(super) fn font_use(&self, attrs: &[Attr]) -> Result<Vec<FontUse>, LowerError> {
        let uses = font_use(&self.cx, &self.declared_fonts, attrs)?;
        debug_assert!(uses
            .iter()
            .all(|u| self
                .declared_fonts
                .iter()
                .any(|(name, f)| f.stack == u.font.stack
                    && self.font_stacks.get(name) == Some(&f.stack))));
        Ok(uses)
    }

    /// Literal choices use compiled stack ids. The host resolves runtime strings
    /// against installed and generic families (LLP 1019 D2).
    pub(super) fn family_code(
        &mut self,
        a: &Attr,
        scope: &Scope,
        locals: u16,
    ) -> Result<Code, LowerError> {
        let mut value = a.value.clone();
        fold_constant_families(&mut value);
        // A choice can mix stack ids, string clears and missing class rows.
        // A bare `none` still needs to fail the string check.
        if !matches!(value, Expr::None(_)) && Self::literal_arms(&value) {
            self.replace_arms(&mut value)?;
            return self.expr_code(&value, scope, locals);
        }
        let (code, ty) = self.typed_code(&value, scope, locals)?;
        if !ty.is_string() && !matches!(&ty, Ty::Option(inner) if inner.is_string()) {
            return err("lower-attr-type", "`font-family` needs a string", a.span);
        }
        self.check_runtime_family(&value, scope, Some(ty))?;
        Ok(code)
    }

    /// An enum paired with an ordinary string widens to `string`. Check
    /// each arm in its own scope while its members are still known.
    fn check_runtime_family(
        &self,
        e: &Expr,
        scope: &Scope,
        ty: Option<Ty>,
    ) -> Result<(), LowerError> {
        let infer = |value| {
            contract_types::infer(value, scope, &self.types.shapes).map_err(|e| LowerError {
                id: e.id,
                message: e.message,
                span: e.span,
            })
        };
        match e {
            Expr::Str(name, span) => self.check_runtime_names(name, *span),
            Expr::Ternary(_, yes, no, _) => {
                self.check_runtime_family(yes, scope, None)?;
                self.check_runtime_family(no, scope, None)
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                let mut inner = scope.clone();
                inner.push_some_of(var, infer(subject)?);
                self.check_runtime_family(some, &inner, None)?;
                self.check_runtime_family(none, scope, None)
            }
            Expr::Let {
                name, value, body, ..
            } => {
                let mut inner = scope.clone();
                inner.push_let(name, 0, infer(value)?);
                self.check_runtime_family(body, &inner, None)
            }
            _ => {
                let ty = match ty {
                    Some(ty) => ty,
                    None => infer(e)?,
                };
                let ty = match ty {
                    Ty::Option(inner) => *inner,
                    ty => ty,
                };
                if let Ty::Enum(members) = ty {
                    for member in members {
                        self.check_runtime_names(&member, e.span())?;
                    }
                }
                Ok(())
            }
        }
    }

    fn check_runtime_names(&self, value: &str, span: Span) -> Result<(), LowerError> {
        for name in family_names(value, span)? {
            if self
                .declared_fonts
                .keys()
                .any(|declared| declared.eq_ignore_ascii_case(&name))
            {
                return err(
                    "lower-font-runtime-bundled",
                    "a runtime `font-family` string may name installed or generic families only; use a literal choice for a bundled font",
                    span,
                );
            }
        }
        Ok(())
    }

    fn literal_arms(e: &Expr) -> bool {
        match e {
            Expr::Str(..) | Expr::None(_) => true,
            Expr::Ternary(_, yes, no, _) => Self::literal_arms(yes) && Self::literal_arms(no),
            Expr::Match { some, none, .. } => Self::literal_arms(some) && Self::literal_arms(none),
            Expr::Let { body, .. } => Self::literal_arms(body),
            _ => false,
        }
    }

    pub(super) fn literal_family_arms(e: &Expr) -> bool {
        let mut folded = e.clone();
        fold_constant_families(&mut folded);
        Self::literal_arms(&folded)
    }

    /// A literal family's stack, declared as `font-family`'s are: `e`, a
    /// string, becomes the stack's number (stage 6 C's type and family
    /// tokens).
    pub(super) fn replace_family(&mut self, e: &mut Expr) -> Result<(), LowerError> {
        self.replace_arms(e)
    }

    fn replace_arms(&mut self, e: &mut Expr) -> Result<(), LowerError> {
        match e {
            // A missing class row leaves the inherited family in effect.
            Expr::None(_) => {}
            // A clear stays a string so the runner retains its written bit.
            Expr::Str(name, _) if family_clear(name) => {}
            Expr::Str(name, span) => {
                // A quoted comma belongs to one family, not a cached list.
                let cache_key = format!("\0{name}");
                let stack = if let Some(stack) = self.font_stacks.get(&cache_key) {
                    *stack
                } else {
                    let names = family_names(name, *span)?;
                    let mut members = Vec::new();
                    let mut single_stack = None;
                    for name in names {
                        let single = if let Some((_, stack)) = self
                            .font_stacks
                            .iter()
                            .find(|(key, _)| key.eq_ignore_ascii_case(&name))
                        {
                            *stack
                        } else {
                            let family = self.b.font_family(name.trim_matches('"'), &[]);
                            let stack = self
                                .b
                                .font_stack(&[(StackMemberKind::Family, Some(family))]);
                            self.font_stacks.insert(name, stack);
                            stack
                        };
                        single_stack = Some(single);
                        let plan = self.b.plan();
                        let member =
                            plan.stack_member(plan.stack(single).members.iter().next().unwrap());
                        members.push((member.kind, member.family));
                    }
                    let stack = if members.len() == 1 {
                        single_stack.unwrap()
                    } else {
                        self.b.font_stack(&members)
                    };
                    self.font_stacks.insert(cache_key, stack);
                    stack
                };
                *e = Expr::Number(stack.0 as f64, *span);
            }
            Expr::Ternary(_, yes, no, _) => {
                self.replace_arms(yes)?;
                self.replace_arms(no)?;
            }
            Expr::Match { some, none, .. } => {
                self.replace_arms(some)?;
                self.replace_arms(none)?;
            }
            Expr::Let { body, .. } => self.replace_arms(body)?,
            _ => unreachable!("literal_arms admitted only these"),
        }
        Ok(())
    }
}

/// The families of `declared` a node's `font-family` (in `attrs`, its
/// rows as lowered) can name, for the face checks: one for a literal, one
/// per declared arm for a choice, each tuple's for a token. The design
/// server's write check calls this too (`theme::rows`).
pub(crate) fn font_use(
    cx: &crate::cx::LowerCx,
    declared: &BTreeMap<String, DeclaredFont>,
    attrs: &[Attr],
) -> Result<Vec<FontUse>, LowerError> {
    font_uses(
        attrs,
        |name| crate::theme::measure_values(cx, name),
        |name| {
            declared
                .iter()
                .find(|(declared, _)| declared.eq_ignore_ascii_case(name))
                .map(|(_, font)| font.clone())
        },
    )
}

pub(super) fn font_uses<F>(
    attrs: &[Attr],
    token_values: impl Fn(&str) -> Option<(exact_forma::Kind, Vec<String>)>,
    declared: impl Fn(&str) -> Option<F>,
) -> Result<Vec<FontUse<F>>, LowerError> {
    let Some(family) = attrs.iter().find(|a| a.name == "font-family") else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    // A family token's name is no family (stage 6 C): the families of
    // its stack, each tuple's, are what the node uses.
    let mut leaves = Vec::new();
    crate::theme::leaves(&family.value, &mut Vec::new(), &mut leaves);
    for leaf in leaves {
        let mut folded = leaf.clone();
        fold_constant_families(&mut folded);
        if let Expr::Str(text, span) = &folded {
            if let Some((_, stacks)) = token_values(text) {
                for stack in stacks {
                    let members =
                        exact_kernel_style::style::theme::typeface::family_members(&stack);
                    names.extend(members.into_iter().filter(|(f, _)| *f).map(|(_, m)| m));
                }
            } else {
                names.extend(family_names(text, *span)?);
            }
        }
    }
    let italic = match attrs.iter().find(|a| a.name == "font-style") {
        None => Some(false),
        Some(a) => match &a.value {
            Expr::Str(s, _) if s == "normal" => Some(false),
            Expr::Str(s, _) if s == "italic" => Some(true),
            Expr::Str(..) => Some(false), // the kernel parser names the invalid value
            _ => None,
        },
    };
    Ok(names
        .iter()
        .filter_map(|name| {
            Some(FontUse {
                font: declared(name)?,
                italic,
            })
        })
        .collect())
}

/// An empty family, `inherit` or `unset` clears the row but keeps its written bit (LLP 1104 D4).
fn family_clear(s: &str) -> bool {
    let s = s.trim();
    s.is_empty() || s.eq_ignore_ascii_case("inherit") || s.eq_ignore_ascii_case("unset")
}

fn fold_constant_families(value: &mut Expr) {
    if let Some(input) = values::enum_argument(value) {
        *value = input.clone();
    }
    match value {
        Expr::Template(parts, span)
            if parts.iter().all(|part| {
                matches!(
                    part,
                    contract_syntax::TemplatePart::Text(_)
                        | contract_syntax::TemplatePart::Expr(Expr::Str(..))
                )
            }) =>
        {
            let text = parts
                .iter()
                .map(|part| match part {
                    contract_syntax::TemplatePart::Text(text)
                    | contract_syntax::TemplatePart::Expr(Expr::Str(text, _)) => text.as_str(),
                    _ => unreachable!(),
                })
                .collect::<String>();
            *value = Expr::Str(text, *span);
        }
        Expr::Ternary(_, yes, no, _) => {
            fold_constant_families(yes);
            fold_constant_families(no);
        }
        Expr::Match { some, none, .. } => {
            fold_constant_families(some);
            fold_constant_families(none);
        }
        Expr::Let { body, .. } => fold_constant_families(body),
        _ => {}
    }
}

fn family_names(value: &str, span: Span) -> Result<Vec<String>, LowerError> {
    if family_clear(value) {
        return Ok(Vec::new());
    }
    exact_forma::family_names(value).map_err(|e| LowerError {
        id: e.id,
        message: e.message,
        span,
    })
}

/// Several pinned weights of one variable file become one face over their
/// span, so the web declares one `@font-face` and fetches the file once.
/// Every host draws a request inside a range at its own `wght` (LLP 1019
/// D2), so a weight between two of them is drawn as asked rather than at
/// the nearer one; the declared weights draw as before. A span another face
/// of the same style overlaps stays apart, since matching would then choose
/// between them.
fn join_pinned_weights(faces: &mut Vec<exact_plan::builder::Face<'_>>, variable: &[bool]) {
    let pinned =
        |i: usize, f: &exact_plan::builder::Face<'_>| variable[i] && f.weight[0] == f.weight[1];
    let mut keep = vec![true; faces.len()];
    for i in 0..faces.len() {
        if !keep[i] || !pinned(i, &faces[i]) {
            continue;
        }
        let group: Vec<usize> = (i..faces.len())
            .filter(|&j| {
                keep[j]
                    && pinned(j, &faces[j])
                    && faces[j].source == faces[i].source
                    && faces[j].italic == faces[i].italic
            })
            .collect();
        if group.len() < 2 {
            continue;
        }
        let low = group.iter().map(|&j| faces[j].weight[0]).min().unwrap();
        let high = group.iter().map(|&j| faces[j].weight[1]).max().unwrap();
        let overlapped = (0..faces.len()).any(|k| {
            !group.contains(&k)
                && keep[k]
                && faces[k].italic == faces[i].italic
                && faces[k].weight[0] <= high
                && faces[k].weight[1] >= low
        });
        if overlapped {
            continue;
        }
        faces[i].weight = [low, high];
        for &j in &group[1..] {
            keep[j] = false;
        }
    }
    let mut keep = keep.into_iter();
    faces.retain(|_| keep.next().unwrap());
}
