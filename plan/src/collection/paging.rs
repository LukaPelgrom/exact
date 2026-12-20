use super::*;

/// The next-page settings carried only in a paged envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paging {
    next_kind: u8,
    cursor_pointer: String,
    query_param: String,
    /// The maximum replies admitted by the page loop.
    pub max_pages: u16,
}

impl Paging {
    /// A cursor supplies a pointer and a query name. Absent, paging follows Link headers.
    pub fn new(max_pages: u16, cursor: Option<(String, String)>) -> Self {
        let next_kind = if cursor.is_some() {
            PAGED_BODY_CURSOR
        } else {
            PAGED_LINK
        };
        let (cursor_pointer, query_param) = cursor.unwrap_or_default();
        Self {
            next_kind,
            cursor_pointer,
            query_param,
            max_pages,
        }
    }

    /// The response-root pointer and query parameter for a body cursor.
    pub fn body_cursor(&self) -> Option<(&str, &str)> {
        (self.next_kind == PAGED_BODY_CURSOR).then_some((&self.cursor_pointer, &self.query_param))
    }

    fn validate(&self, plan: &Plan, decl: &Declaration) -> Result<(), Error> {
        let bad = || named(&decl.name, Refusal::Source);
        let source = decl.served.as_ref().ok_or_else(bad)?.source;
        let fetch = &plan.fetches[source.0 as usize];
        let source_name_id = plan.sources[fetch.source.0 as usize].name;
        let name = plan.str(source_name_id);
        if !(1..=1000).contains(&self.max_pages)
            || plan.str(fetch.method) != "GET"
            || !plan.str(fetch.body).is_empty()
            || plan
                .resources
                .iter()
                .any(|row| row.source == source_name_id || plan.str(row.source) == name)
            || sends_from(plan, source_name_id, name)
        {
            return Err(bad());
        }
        if let Some((pointer, query_param)) = self.body_cursor() {
            if !pointers_disjoint(plan.str(fetch.pointer), pointer)
                || !paging_query_param_ok(query_param)
                || paging_query_collision(plan.str(fetch.url), query_param)
            {
                return Err(bad());
            }
        } else if self.next_kind != PAGED_LINK
            || !self.cursor_pointer.is_empty()
            || !self.query_param.is_empty()
        {
            return Err(bad());
        }
        Ok(())
    }
}

/// Validate both RFC 6901 pointers and return `true` iff neither is a prefix of the other,
/// without allocating token vectors.
fn pointers_disjoint(a: &str, b: &str) -> bool {
    let (Some(ra), Some(rb)) = (a.strip_prefix('/'), b.strip_prefix('/')) else {
        return false;
    };
    let (mut ia, mut ib) = (ra.split('/'), rb.split('/'));
    let (mut n, mut diverged) = (0usize, false);
    loop {
        match (ia.next(), ib.next()) {
            (Some(ta), Some(tb)) => {
                n += 1;
                let (Some(ua), Some(ub)) = (unescape_pointer_token(ta), unescape_pointer_token(tb))
                else {
                    return false;
                };
                diverged |= ua != ub;
            }
            (Some(t), None) | (None, Some(t)) => {
                n += 1;
                if unescape_pointer_token(t).is_none() {
                    return false;
                }
            }
            (None, None) => return diverged,
        }
        if n > FIELD_POINTER_DEPTH {
            return false;
        }
    }
}

// A placeholder is itself a resource row. Sends carry the source as their second operand.
fn sends_from(plan: &Plan, source_id: StrId, source: &str) -> bool {
    let mut sends = false;
    let mut code_reader = plan.code.reader();
    plan.each_code(&mut |code| {
        if sends {
            return;
        }
        let Some(bytes) = code_reader.get(code) else {
            sends = true;
            return;
        };
        let mut reader = Reader::new(&bytes);
        while !sends && !reader.is_empty() {
            let at = reader.position();
            sends = instruction(&mut reader, &mut 0).is_none_or(|(op, _)| {
                op == Opcode::Send && {
                    let id = StrId(word(&bytes, at + 5));
                    id == source_id || plan.str(id) == source
                }
            });
        }
    });
    sends
}

/// A paging parameter name as sent in one query field.
pub fn paging_query_param_ok(name: &str) -> bool {
    (1..=256).contains(&name.len())
        && !name.contains(|ch: char| ch.is_whitespace() || ch.is_control() || "?&=#".contains(ch))
}

/// Whether the URL already names a query field after form decoding its name.
pub fn paging_query_collision(url: &str, name: &str) -> bool {
    let without_fragment = url.split('#').next().unwrap_or_default();
    without_fragment.split_once('?').is_some_and(|(_, query)| {
        form_urlencoded::parse(query.as_bytes()).any(|(key, _)| key == name)
    })
}

impl CollectionPlan {
    /// Wrap a validated served envelope with independently selected paging metadata.
    pub fn from_plan_paged(
        plan: Plan,
        declaration: Declaration,
        paging: &Paging,
    ) -> Result<(Self, Vec<u8>), Error> {
        let (mut plan, served) = Self::from_plan(plan, declaration)?;
        paging.validate(plan.plan(), plan.declaration())?;
        plan.paging = Some(Box::new(paging.clone()));
        let mut settings = Writer::default();
        paging.write_fields(&mut settings);
        let blocks = [settings.into_vec(), served];
        let mut frame = Writer::with_capacity(20 + blocks[0].len() + blocks[1].len());
        frame.bytes(MAGIC);
        frame.u64(SERVED_PAGED_DIGEST);
        for index in PAGED_BLOCK_ORDER {
            let part = &blocks[index];
            frame.u32(
                u32::try_from(part.len())
                    .map_err(|_| named(&plan.declaration.name, Refusal::TooLarge))?,
            );
            frame.bytes(part);
        }
        Ok((plan, frame.into_vec()))
    }

    /// Open a paged envelope and return its settings beside the validated collection plan.
    pub fn decode_paged(bytes: &[u8], admission: Admission) -> Result<(Self, Paging), Error> {
        let mut frame = Reader::new(bytes);
        if frame.bytes(4)? != MAGIC {
            return Err(PlanError::BadMagic.into());
        }
        let digest = frame.u64()?;
        if digest != SERVED_PAGED_DIGEST {
            return Err(PlanError::FormatDigestMismatch {
                expected: SERVED_PAGED_DIGEST,
                actual: digest,
            }
            .into());
        }
        let mut blocks = [&[][..]; 2];
        for index in PAGED_BLOCK_ORDER {
            let len = frame.u32()? as usize;
            blocks[index] = frame.bytes(len)?;
        }
        let [settings, served] = blocks;
        let mut settings = Reader::new(settings);
        let paging = Paging::read_fields(&mut settings)?;
        if !settings.is_empty() {
            return Err(PlanError::TrailingBytes(settings.remaining()).into());
        }
        if !frame.is_empty() {
            return Err(PlanError::TrailingBytes(frame.remaining()).into());
        }
        // A paged envelope wraps a served form, never a projected origin order.
        let mut plan = Self::decode_served_extended(served, admission)?;
        paging.validate(plan.plan(), plan.declaration())?;
        plan.paging = Some(Box::new(paging.clone()));
        Ok((plan, paging))
    }

    /// A development host's reader of any envelope: a paged envelope, which its digest
    /// names, by [`CollectionPlan::decode_paged`], and any other by `read`.
    pub fn decode_with_paging(
        bytes: &[u8],
        admission: Admission,
        read: fn(&[u8], Admission) -> Result<Self, Error>,
    ) -> Result<Self, Error> {
        match bytes.get(4..12) == Some(&SERVED_PAGED_DIGEST.to_le_bytes()[..]) {
            true => Self::decode_paged(bytes, admission).map(|(plan, _)| plan),
            false => read(bytes, admission),
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/paged_collection.rs"));
