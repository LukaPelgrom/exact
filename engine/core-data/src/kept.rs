//! Declared-source `keep` identity, encoding, and `no-store` detection for `CoreEngine`
//! (`LLP 1162.000` D2, `LLP 1240.002` D4).
//!
//! Pure `#![no_std]` with zero extra crate dependencies so `exact-core-data`, `exact-core-plan`,
//! and `exact-core-engine` keep their strict dependency gate intact.

use super::*;
use alloc::borrow::ToOwned;
use exact_plan::ResourcesRow;

/// Magic header for `CoreEngine` kept-answer images (`LLP 1240.002` D4).
const MAGIC: &[u8; 4] = b"EXKP";
const VERSION: u16 = 1;
/// Account-scoped `EXKP` image carrying a length-prefixed UTF-8 `account_key` (`LLP 1172.009` step 3).
const VERSION_SCOPED: u16 = 2;
/// Unscoped `EXKP` image with optional per-entry `ETag` / `Last-Modified` validators (`LLP 1240.004` D2).
const VERSION_VALIDATORS: u16 = 3;
/// Account-scoped `EXKP` image with optional per-entry `ETag` / `Last-Modified` validators (`LLP 1240.004` D2).
const VERSION_SCOPED_VALIDATORS: u16 = 4;
/// Maximum encoded bytes for a single kept resource value (`LLP 1162.000` D2).
pub const KEPT_ENTRY_BYTES: usize = 256 * 1024;
/// Maximum encoded bytes for an entire kept image (`LLP 1162.000` D2).
pub const KEPT_IMAGE_BYTES: usize = 512 * 1024;
/// Maximum UTF-8 bytes for an `ETag` or `Last-Modified` validator stored in `EXKP` (`LLP 1240.004` D2).
pub const KEPT_VALIDATOR_BYTES: usize = 512;

fn eligible(row: &ResourcesRow) -> bool {
    row.keep && !row.transient && row.each.len == 0
}

/// Whether resource `i` is a root declared-source resource eligible for `keep`.
#[inline]
pub fn kept_declared(plan: &Plan, i: usize) -> bool {
    plan.resources
        .get(i)
        .is_some_and(|row| eligible(row) && plan.fetch_named(plan.str(row.source)).is_some())
}

/// Whether `plan` declares any `keep` declared-source resource.
#[inline]
pub fn has_kept_declared(plan: &Plan) -> bool {
    (0..plan.resources.len()).any(|i| kept_declared(plan, i))
}

/// Whether `fetch` interpolates a `{secret:...}` token in any header.
fn fetch_row_uses_secret(plan: &Plan, fetch: &exact_plan::FetchesRow) -> bool {
    plan.fetch_parts(fetch.headers)
        .any(|(_, value)| value.contains("{secret:"))
}

/// Whether resource `i`'s declared HTTP source interpolates a `{secret:...}` token in any header.
pub fn fetch_uses_secret(plan: &Plan, i: usize) -> bool {
    plan.resources
        .get(i)
        .and_then(|r| plan.fetch_named(plan.str(r.source)))
        .is_some_and(|f| fetch_row_uses_secret(plan, f))
}

/// Canonical SHA-256 identity key for an unauthenticated kept declared resource's request.
/// Refuses secret-bearing resources (returns `None`); those require [`request_key_scoped`]
/// with a non-empty `account_key` (`LLP 1172.009` step 3).
pub fn request_key(plan: &Plan, i: usize, args: &[Value]) -> Option<[u8; 32]> {
    request_key_scoped(plan, i, args, None)
}

fn write_str(w: &mut exact_plan::bytes::Writer, s: &str) {
    w.u8(2);
    w.string(s);
}

fn write_num(w: &mut exact_plan::bytes::Writer, n: f64) {
    w.u8(0);
    w.f64(n);
}

/// Canonical SHA-256 identity key for a kept declared resource's request, optionally scoped to
/// `account_key` (`LLP 1172.009` step 3). Secret-bearing resources strictly require a non-empty
/// `account_key`; otherwise this fails closed with `None`.
pub fn request_key_scoped(
    plan: &Plan,
    i: usize,
    args: &[Value],
    account_key: Option<&str>,
) -> Option<[u8; 32]> {
    let row = plan.resources.get(i)?;
    let fetch = plan.fetch_named(plan.str(row.source))?;
    let account = account_key.filter(|k| !k.is_empty());
    if fetch_row_uses_secret(plan, fetch) && account.is_none() {
        return None;
    }
    let mut w = exact_plan::bytes::Writer::default();
    w.u8(6);
    w.u32(if account.is_some() { 12 } else { 11 });
    for s in [row.source, fetch.method, fetch.url, fetch.origin] {
        write_str(&mut w, plan.str(s));
    }
    for range in [fetch.params, fetch.headers] {
        w.u8(6);
        w.u32(range.len * 2);
        for (n, v) in plan.fetch_parts(range) {
            write_str(&mut w, n);
            write_str(&mut w, v);
        }
    }
    for s in [fetch.body, fetch.document, fetch.pointer] {
        write_str(&mut w, plan.str(s));
    }
    w.u8(6);
    let type_count_pos = w.len();
    w.u32(0);
    let mut stack_places = [0u32; 64];
    let mut heap_places = Vec::new();
    let places: &mut [u32] = if plan.types.len() <= stack_places.len() {
        &mut stack_places[..plan.types.len()]
    } else {
        heap_places.resize(plan.types.len(), 0);
        &mut heap_places
    };
    let mut type_count = 0u32;
    for p in plan.sources[fetch.source.0 as usize].params.iter() {
        let ty = plan.source_params[p.0 as usize].ty;
        type_print(plan, ty, places, &mut w, &mut type_count)?;
    }
    type_print(plan, row.ty, places, &mut w, &mut type_count)?;
    w.u8(6);
    w.u32(args.len() as u32);
    for a in args {
        a.encode(&mut w);
    }
    if let Some(account) = account {
        write_str(&mut w, account);
    }
    let mut bytes = w.into_vec();
    bytes[type_count_pos..type_count_pos + 4].copy_from_slice(&type_count.to_le_bytes());
    Some(exact_core::sha256(&bytes))
}

fn type_print(
    plan: &Plan,
    ty: exact_plan::TypesId,
    places: &mut [u32],
    w: &mut exact_plan::bytes::Writer,
    count: &mut u32,
) -> Option<()> {
    let place = places.get_mut(ty.0 as usize)?;
    if *place != 0 {
        write_num(w, -f64::from(*place));
        *count += 1;
        return Some(());
    }
    *place = *count + 1;
    let row = plan.type_(ty);
    write_num(w, row.kind as u8 as f64);
    write_str(w, plan.str(row.name));
    write_num(w, f64::from(plan.list_maximum(ty).map_or(0, |m| m.get())));
    w.u8(1);
    w.u8(u8::from(row.elem.is_some()));
    *count += 4;
    if let Some(elem) = row.elem {
        type_print(plan, elem, places, w, count)?;
    }
    write_num(w, row.fields.len as f64);
    *count += 1;
    for f in row.fields.iter() {
        let f = plan.field(f);
        write_str(w, plan.str(f.name));
        *count += 1;
        type_print(plan, f.ty, places, w, count)?;
    }
    Some(())
}

fn encoded_len_fits(value: &Value, used: &mut usize, limit: usize) -> bool {
    *used = used.saturating_add(match value {
        Value::Number(_) => 9,
        Value::Bool(_) => 2,
        Value::HeapStr(_) | Value::InlineStr(_) => 5 + value.text_len(),
        Value::Unit | Value::Option(_) => 1,
        Value::List(_) | Value::Record(_) => 5,
    });
    if *used > limit {
        return false;
    }
    match value {
        Value::Option(Some(inner)) => encoded_len_fits(inner, used, limit),
        Value::List(items) | Value::Record(items) => {
            items.iter().all(|v| encoded_len_fits(v, used, limit))
        }
        _ => true,
    }
}

/// One kept resource entry: canonical request identity, typed value, and optional HTTP
/// validators (`ETag` / `Last-Modified`) for conditional `304` relaunch refresh (`LLP 1240.004` D2).
#[derive(Clone, Debug, PartialEq)]
pub struct KeptEntry {
    pub key: [u8; 32],
    pub value: Value,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Decoded kept entries keyed by resource name.
/// `account_key` is `None` for public (`EXKP` v1/v3) images and `Some(key)` for account-partitioned
/// (`EXKP` v2/v4) images (`LLP 1172.009` step 3, `LLP 1240.004` D2).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeptImage {
    pub account_key: Option<String>,
    pub entries: BTreeMap<String, KeptEntry>,
}

#[inline]
fn valid_validator_str(raw: &str) -> Option<&str> {
    let s = raw.trim();
    (!s.is_empty() && s.len() <= KEPT_VALIDATOR_BYTES && s.bytes().all(|b| b >= 0x20 && b != 0x7f))
        .then_some(s)
}

/// Validate a single HTTP validator header value (`ETag` / `Last-Modified`) fail-closed (`P13`):
/// non-empty, `<= KEPT_VALIDATOR_BYTES`, and free of ASCII control characters (`CR`/`LF`/`NUL`/CTL).
pub fn valid_validator(raw: &str) -> Option<String> {
    valid_validator_str(raw).map(str::to_owned)
}

fn extract_validators_str(headers: &[(String, String)]) -> (Option<&str>, Option<&str>) {
    let mut etag = None;
    let mut last_modified = None;
    for (name, value) in headers {
        if etag.is_none() && name.eq_ignore_ascii_case("etag") {
            etag = valid_validator_str(value);
        } else if last_modified.is_none() && name.eq_ignore_ascii_case("last-modified") {
            last_modified = valid_validator_str(value);
        }
    }
    (etag, last_modified)
}

/// Extract validated `(etag, last_modified)` headers from an HTTP response.
pub fn extract_validators(headers: &[(String, String)]) -> (Option<String>, Option<String>) {
    let (etag, last_modified) = extract_validators_str(headers);
    (etag.map(str::to_owned), last_modified.map(str::to_owned))
}

impl KeptImage {
    /// Construct an empty kept image scoped to `account_key`.
    pub fn for_account(account_key: String) -> Self {
        Self {
            account_key: (!account_key.is_empty()).then_some(account_key),
            entries: BTreeMap::new(),
        }
    }

    /// Look up a kept value for resource `i` whose evaluated launch arguments match `args`
    /// under this image's `account_key` scope.
    pub fn match_resource(&self, plan: &Plan, i: usize, args: &[Value]) -> Option<Value> {
        self.match_entry(plan, i, args).map(|e| e.value.clone())
    }

    /// Look up the full `KeptEntry` for resource `i` whose evaluated arguments match `args`.
    pub fn match_entry(&self, plan: &Plan, i: usize, args: &[Value]) -> Option<&KeptEntry> {
        let row = plan.resources.get(i).filter(|r| eligible(r))?;
        let entry = self.entries.get(plan.str(row.name))?;
        let expected_key = request_key_scoped(plan, i, args, self.account_key.as_deref())?;
        (entry.key == expected_key && entry.value.conforms(plan, row.ty)).then_some(entry)
    }

    /// Look up a kept entry for resource `i` directly by its precomputed `request_key`.
    pub fn entry_by_key(
        &self,
        plan: &Plan,
        i: usize,
        expected_key: [u8; 32],
    ) -> Option<&KeptEntry> {
        let row = kept_declared(plan, i).then(|| &plan.resources[i])?;
        self.entries
            .get(plan.str(row.name))
            .filter(|e| e.key == expected_key && e.value.conforms(plan, row.ty))
    }

    /// Remove any stored entry for resource `i`. Returns `true` iff an entry was removed.
    pub fn remove_resource(&mut self, plan: &Plan, i: usize) -> bool {
        plan.resources
            .get(i)
            .is_some_and(|r| self.entries.remove(plan.str(r.name)).is_some())
    }

    /// Update validators on an existing kept entry after a `304 Not Modified`.
    /// Returns `true` iff the stored validators changed (`P1`: zero dirty write on identical `304`).
    pub fn update_validators(
        &mut self,
        plan: &Plan,
        i: usize,
        expected_key: [u8; 32],
        headers: &[(String, String)],
    ) -> bool {
        let Some(entry) = plan
            .resources
            .get(i)
            .and_then(|r| self.entries.get_mut(plan.str(r.name)))
            .filter(|e| e.key == expected_key)
        else {
            return false;
        };
        let (new_etag, new_lm) = extract_validators_str(headers);
        let mut changed = false;
        for (slot, next) in [
            (&mut entry.etag, new_etag),
            (&mut entry.last_modified, new_lm),
        ] {
            if let Some(val) = next.filter(|&v| slot.as_deref() != Some(v)) {
                *slot = Some(val.to_owned());
                changed = true;
            }
        }
        changed
    }

    /// Record or replace a kept answer for resource `i` with `request_key` and no validators.
    pub fn record(&mut self, plan: &Plan, i: usize, key: [u8; 32], value: Value) -> bool {
        self.record_with_validators(plan, i, key, value, None, None)
    }

    /// Record or replace a kept answer for resource `i` with `request_key` and optional validators.
    /// Returns `true` iff the stored image changed (enabling zero-work `take_kept()` on unchanged turns).
    pub fn record_with_validators(
        &mut self,
        plan: &Plan,
        i: usize,
        key: [u8; 32],
        value: Value,
        etag: Option<String>,
        last_modified: Option<String>,
    ) -> bool {
        let Some(row) = plan.resources.get(i).filter(|r| eligible(r)) else {
            return false;
        };
        let Some(fetch) = plan.fetch_named(plan.str(row.source)) else {
            return false;
        };
        if fetch_row_uses_secret(plan, fetch)
            && self.account_key.as_deref().is_none_or(str::is_empty)
            || !encoded_len_fits(&value, &mut 0, KEPT_ENTRY_BYTES)
        {
            return false;
        }
        let next = KeptEntry {
            key,
            value,
            etag: etag.and_then(|v| valid_validator(&v)),
            last_modified: last_modified.and_then(|v| valid_validator(&v)),
        };
        let name = plan.str(row.name);
        if self.entries.get(name) == Some(&next) {
            return false;
        }
        self.entries.insert(name.to_owned(), next);
        true
    }

    /// Encode this image in `EXKP` v3 (unscoped) or `EXKP` v4 (account-scoped) format, bounded by
    /// `KEPT_IMAGE_BYTES`. Entries whose encoded value exceeds `KEPT_ENTRY_BYTES` or
    /// would overflow `KEPT_IMAGE_BYTES` are skipped cleanly.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = exact_plan::bytes::Writer::default();
        w.bytes(MAGIC);
        let push_u16 = |w: &mut exact_plan::bytes::Writer, s: &str| {
            w.u16(s.len() as u16);
            w.bytes(s.as_bytes());
        };
        if let Some(account) = self.account_key.as_deref().filter(|k| !k.is_empty()) {
            if u16::try_from(account.len()).is_err() {
                return Vec::new();
            }
            w.u16(VERSION_SCOPED_VALIDATORS);
            push_u16(&mut w, account);
        } else {
            w.u16(VERSION_VALIDATORS);
        }
        let count_pos = w.len();
        w.u16(0);
        let mut written = 0u16;
        for (name, entry) in &self.entries {
            let etag = entry.etag.as_deref().unwrap_or("");
            let lm = entry.last_modified.as_deref().unwrap_or("");
            let mut val_len = 0;
            if u16::try_from(name.len()).is_err()
                || u16::try_from(etag.len()).is_err()
                || u16::try_from(lm.len()).is_err()
                || !encoded_len_fits(&entry.value, &mut val_len, KEPT_ENTRY_BYTES)
            {
                continue;
            }
            let entry_size = 2 + name.len() + 32 + 2 + etag.len() + 2 + lm.len() + 4 + val_len;
            if w.len().saturating_add(entry_size) > KEPT_IMAGE_BYTES {
                continue;
            }
            push_u16(&mut w, name);
            w.bytes(&entry.key);
            push_u16(&mut w, etag);
            push_u16(&mut w, lm);
            w.u32(val_len as u32);
            entry.value.encode(&mut w);
            written = written.saturating_add(1);
        }
        let mut out = w.into_vec();
        out[count_pos..count_pos + 2].copy_from_slice(&written.to_le_bytes());
        out
    }

    /// Fail-closed decode of an unauthenticated `EXKP` v1/v3 image against `plan`.
    /// Refuses v2/v4 account-scoped images and refuses any secret-bearing resource entry.
    pub fn decode(plan: &Plan, bytes: &[u8]) -> Option<Self> {
        Self::decode_for_account(plan, bytes, None)
    }

    /// Fail-closed decode of an `EXKP` image against `plan` and `expected_account`.
    /// - `expected_account == None`: accepts only v1/v3 images containing zero secret-bearing entries.
    /// - `expected_account == Some(key)`: requires non-empty `key`, accepts only v2/v4 images whose
    ///   embedded `account_key` exactly equals `key`.
    pub fn decode_for_account(
        plan: &Plan,
        bytes: &[u8],
        expected_account: Option<&str>,
    ) -> Option<Self> {
        if bytes.len() < 8 || bytes.len() > KEPT_IMAGE_BYTES || &bytes[0..4] != MAGIC {
            return None;
        }
        use exact_plan::bytes::Reader;
        fn read_str<'a>(input: &mut Reader<'a>) -> Option<&'a str> {
            let len = input.u16().ok()?;
            core::str::from_utf8(input.bytes(len as usize).ok()?).ok()
        }
        let mut input = Reader::new(&bytes[4..]);
        let version = input.u16().ok()?;
        let (account_key, has_validators) = match (version, expected_account) {
            (VERSION, None) => (None, false),
            (VERSION_VALIDATORS, None) => (None, true),
            (VERSION_SCOPED | VERSION_SCOPED_VALIDATORS, Some(expected))
                if !expected.is_empty() && read_str(&mut input)? == expected =>
            {
                (
                    Some(expected.to_owned()),
                    version == VERSION_SCOPED_VALIDATORS,
                )
            }
            _ => return None,
        };
        let count = input.u16().ok()?;
        let resources = plan
            .resources
            .iter()
            .filter(|r| eligible(r))
            .map(|r| (plan.str(r.name), r));
        // Bound linear scans to a few entries. Larger images index both sides of the join.
        let indexes = (count > 4).then(|| {
            let rows: FastMap<_, _> = resources.clone().rev().collect();
            let fetches: FastMap<_, _> = plan
                .fetches
                .iter()
                .rev()
                .map(|f| (plan.str(plan.sources[f.source.0 as usize].name), f))
                .collect();
            (rows, fetches)
        });
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let name = read_str(&mut input)?;
            let key = input.bytes(32).ok()?.try_into().ok()?;
            let mut validator = || {
                let s = if has_validators {
                    read_str(&mut input)?
                } else {
                    ""
                };
                if s.is_empty() {
                    Some(None)
                } else {
                    valid_validator(s).map(Some)
                }
            };
            let etag = validator()?;
            let last_modified = validator()?;
            let len = input.u32().ok()? as usize;
            if len > KEPT_ENTRY_BYTES {
                return None;
            }
            let vbytes = input.bytes(len).ok()?;
            let (row, fetch) = match &indexes {
                Some((rows, fetches)) => {
                    let row = *rows.get(name)?;
                    (row, *fetches.get(plan.str(row.source))?)
                }
                None => {
                    let (_, row) = resources.clone().find(|(n, _)| *n == name)?;
                    (row, plan.fetch_named(plan.str(row.source))?)
                }
            };
            if account_key.is_none() && fetch_row_uses_secret(plan, fetch) {
                return None;
            }
            let value = Value::from_bytes(vbytes)
                .ok()
                .filter(|v| v.conforms(plan, row.ty))?;
            let entry = KeptEntry {
                key,
                value,
                etag,
                last_modified,
            };
            if entries.insert(name.to_owned(), entry).is_some() {
                return None;
            }
        }
        input.is_empty().then_some(Self {
            account_key,
            entries,
        })
    }
}

/// Returns `true` if any `Cache-Control` response header contains the `no-store` directive
/// (RFC 9111 §5.2.2.5, case-insensitive).
pub fn says_no_store(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("cache-control")
            && value.split(',').any(|part| {
                let directive = part.trim().split('=').next().unwrap_or("").trim();
                directive.eq_ignore_ascii_case("no-store")
            })
    })
}

/// Returns `true` if any `Vary` response header contains `*` (RFC 9111 §4.1).
pub fn says_vary_star(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("vary") && value.split(',').any(|part| part.trim() == "*")
    })
}

/// Returns `true` if HTTP response headers forbid keeping the representation (`no-store` or `Vary: *`).
pub fn forbids_keep(headers: &[(String, String)]) -> bool {
    says_no_store(headers) || says_vary_star(headers)
}
