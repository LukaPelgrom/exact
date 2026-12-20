use crate::config::{parse_callback, Endpoints};
use crate::transport::{contains_credential, BorrowStr, TokenFields};
use crate::{
    account_key, hex_digest, AuthConfig, AuthError, AuthOutcome, TokenResponse, TokenTransport,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use exact_secrets::{check_app_name, CredentialLease, LeasedBackend, SecretError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::time::Duration;
use subtle::ConstantTimeEq;
use url::{form_urlencoded, Url};

const SESSION: &str = "auth.session";
const VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountState {
    SignedOut,
    SignedIn,
    Locked,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountSnapshot {
    pub state: AccountState,
    pub subject: String,
    pub issuer: String,
    pub account_key: String,
    pub generation: u64,
    pub error: String,
}

impl AccountSnapshot {
    fn empty(state: AccountState, generation: u64) -> Self {
        Self {
            state,
            generation,
            subject: String::new(),
            issuer: String::new(),
            account_key: String::new(),
            error: String::new(),
        }
    }
}

#[derive(Debug)]
pub struct PendingAuthRequest {
    pub authorize_url: String,
    pub state: String,
    pub nonce_generation: u64,
}

struct Pending {
    id: u64,
    revision: u64,
    state: String,
    exchange: Exchange,
}

enum Exchange {
    Awaiting(String),
    Exchanged {
        code: String,
        tokens: TokenFields,
        expires_at: Option<Deadline>,
    },
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
enum Deadline {
    Seconds(u64),
    Precise(Duration),
}

impl Deadline {
    // Bound wire lifetimes and stored deadlines to an unsigned nanosecond count.
    const MAX: Duration = Duration::from_nanos(u64::MAX);

    fn elapsed(self) -> Option<Duration> {
        match self {
            Self::Seconds(seconds) => seconds.checked_mul(1_000_000_000).map(Duration::from_nanos),
            Self::Precise(elapsed) => (elapsed <= Self::MAX).then_some(elapsed),
        }
    }

    fn from_lifetime(started: Duration, seconds: u64) -> Result<Self, AuthError> {
        Self::Seconds(seconds)
            .elapsed()
            .and_then(|d| started.checked_add(d))
            .filter(|d| *d <= Self::MAX)
            .map(Self::Precise)
            .ok_or(AuthError::InvalidTokenResponse)
    }
}

fn slot_key<'b>(buf: &'b mut [u8; 32], refresh: bool, name: &str, slot: u8) -> &'b str {
    let hash = token_hash_hex(name);
    let binding = std::str::from_utf8(&hash[..16]).expect("hex");
    let prefix = if refresh { "auth.rslot." } else { "auth.slot." };
    let mut cursor = std::io::Cursor::new(&mut buf[..]);
    write!(cursor, "{prefix}{binding}.{slot}").expect("slot key fits in 32 bytes");
    let len = cursor.position() as usize;
    std::str::from_utf8(&buf[..len]).expect("ASCII")
}

fn clear_slot(b: &impl CredentialLease, s: &str, slot: u8) -> Result<(), AuthError> {
    let mut buf = [0u8; 32];
    let access = write_confirmed(b, slot_key(&mut buf, false, s, slot), None);
    match write_confirmed(b, slot_key(&mut buf, true, s, slot), None) {
        Err(AuthError::Locked) => Err(AuthError::Locked),
        refresh => access.and(refresh),
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Tombstone {
    v: u8,
    state: State,
    rev: u64,
    access_secret: String,
    cleanup: Vec<u8>,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
enum State {
    #[serde(rename = "signed_out")]
    SignedOut,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
enum Stored {
    Login(Login),
    SignedOut(Tombstone),
}

impl Stored {
    fn revision(&self) -> u64 {
        match self {
            Self::Login(l) => l.rev,
            Self::SignedOut(t) => t.rev,
        }
    }

    fn login(&self) -> Option<&Login> {
        if let Self::Login(l) = self {
            Some(l)
        } else {
            None
        }
    }

    fn tombstone(&self) -> Option<&Tombstone> {
        if let Self::SignedOut(r) = self {
            Some(r)
        } else {
            None
        }
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Login<S = String> {
    v: u8,
    access_secret: S,
    slot: u8,
    rev: u64,
    issuer: S,
    subject: S,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_id: Option<S>,
    expires_at: Option<Deadline>,
    refresh_hash: Option<S>,
    /// How many refreshes this login committed. A refresh keeps the login's revision.
    #[serde(default, skip_serializing_if = "is_zero")]
    turn: u64,
}

fn is_zero(turn: &u64) -> bool {
    *turn == 0
}

impl<S: AsRef<str>> Login<S> {
    fn is_valid(&self) -> bool {
        self.v == VERSION
            && self.slot <= 1
            && !self.subject.as_ref().is_empty()
            && self.expires_at.is_none_or(|e| e.elapsed().is_some())
            && check_app_name(self.access_secret.as_ref()).is_ok()
    }
}

impl Login {
    fn snapshot(&self, generation: u64) -> AccountSnapshot {
        AccountSnapshot {
            account_key: account_key(&self.issuer, &self.subject),
            subject: self.subject.clone(),
            issuer: self.issuer.clone(),
            ..AccountSnapshot::empty(AccountState::SignedIn, generation)
        }
    }

    fn read_access(&self, backend: &impl CredentialLease) -> Result<String, AuthError> {
        let mut kb = [0u8; 32];
        let mut value = backend
            .read_credential(slot_key(&mut kb, false, &self.access_secret, self.slot))?
            .ok_or(AuthError::CredentialRecovery)?;
        let sep = value.find('\n').ok_or(AuthError::CredentialRecovery)?;
        let (tag, rest) = value.split_at(sep);
        if rest.len() <= 1 || tag.as_bytes() != access_tag_hex_for(self, &rest[1..])? {
            return Err(AuthError::CredentialRecovery);
        }
        value.drain(..=sep);
        Ok(value)
    }

    fn read_refresh(&self, backend: &impl CredentialLease) -> Result<Option<String>, AuthError> {
        let Some(hash) = &self.refresh_hash else {
            return Ok(None);
        };
        let mut kb = [0u8; 32];
        backend
            .read_credential(slot_key(&mut kb, true, &self.access_secret, self.slot))?
            .filter(|v| !v.is_empty() && token_hash_hex(v).as_slice() == hash.as_bytes())
            .map(Some)
            .ok_or(AuthError::CredentialRecovery)
    }
}

#[derive(Clone, Copy)]
enum Fence {
    Record,
    SignOut(u64),
}

/// The carrier runs token exchange and leased credential I/O on its worker.
pub struct AuthSessionController<'a, B: LeasedBackend, T: TokenTransport> {
    config: AuthConfig,
    endpoints: Endpoints,
    backend: &'a B,
    transport: T,
    snapshot: AccountSnapshot,
    pending: Option<Pending>,
    stored: Option<Stored>,
    /// Exact serialized JSON of `SESSION` corresponding to `stored`, enabling zero-parse
    /// unchanged checks on `try_follow_store` and `check_current`.
    stored_raw: Option<String>,
    recovery: Option<Stored>,
    load_error: Option<AuthError>,
    fence: Option<Fence>,
    /// A refresh's answer the store would not take, committed by the next refresh.
    unsettled: Option<RefreshCompletion>,
    #[cfg(test)]
    test_clock: Option<&'a (dyn Fn() -> Duration + Sync)>,
}

impl<'a, B: LeasedBackend, T: TokenTransport> AuthSessionController<'a, B, T> {
    pub fn new(config: AuthConfig, backend: &'a B, transport: T) -> Result<Self, AuthError> {
        let endpoints = config.endpoints()?;
        Ok(Self {
            config,
            endpoints,
            backend,
            transport,
            snapshot: AccountSnapshot::empty(AccountState::SignedOut, 0),
            pending: None,
            stored: None,
            stored_raw: None,
            recovery: None,
            load_error: None,
            fence: None,
            unsettled: None,
            #[cfg(test)]
            test_clock: None,
        })
    }

    pub fn snapshot(&self) -> &AccountSnapshot {
        &self.snapshot
    }

    /// Load the committed account before serving requests or accepting sign-in.
    pub fn load_initial(&mut self) -> Result<&AccountSnapshot, AuthError> {
        let lease = self.backend.lease().map_err(AuthError::from);
        self.load_under(lease.as_ref().map_err(|&error| error))
    }

    fn load_under(
        &mut self,
        lease: Result<&impl CredentialLease, AuthError>,
    ) -> Result<&AccountSnapshot, AuthError> {
        if let Err(mut error) = lease.and_then(|lease| self.restore(lease)) {
            if error == AuthError::StorageBusy
                && self.load_error == Some(AuthError::CredentialCleanup)
                && self.pending_cleanup().is_some()
            {
                error = AuthError::CredentialCleanup;
            }
            self.publish_load_error(error);
            if error != AuthError::Locked {
                return Err(error);
            }
        } else {
            self.load_error = None;
        }
        Ok(&self.snapshot)
    }

    fn publish_load_error(&mut self, error: AuthError) {
        self.load_error = Some(error);
        let state = match error {
            AuthError::Locked => AccountState::Locked,
            _ => AccountState::Unavailable,
        };
        self.snapshot = AccountSnapshot::empty(state, self.snapshot.generation);
        self.snapshot.error = error.detail().0.into();
    }

    fn restore(&mut self, lease: &impl CredentialLease) -> Result<(), AuthError> {
        lease.confirm_durability()?;
        let raw = read_raw_record(lease)?;
        let stored = raw.as_deref().map(parse_record).transpose()?;
        // A refresh rewrites the record under the same login: no change of login.
        let changed = self.stored != stored && !refreshed(self.stored.as_ref(), stored.as_ref());
        let had_login = self.stored.as_ref().and_then(Stored::login).is_some();
        let login = stored.as_ref().and_then(Stored::login);
        let revision = stored.as_ref().map_or(0, Stored::revision);
        let generation = if changed && (login.is_some() || had_login) {
            revision.max(next_generation(self.snapshot.generation)?)
        } else {
            revision.max(self.snapshot.generation)
        };
        let snapshot = if let Some(login) = login {
            match self.restore_login(lease, login, generation) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    // Sign-out can clear this exact record even when it cannot supply a bearer.
                    self.recovery = stored;
                    return Err(error);
                }
            }
        } else {
            AccountSnapshot::empty(AccountState::SignedOut, generation)
        };
        self.recovery = None;
        self.stored = stored;
        self.stored_raw = raw;
        if changed {
            self.pending = None;
        }
        if snapshot.state == AccountState::SignedOut {
            self.snapshot.generation = generation;
            self.finish_cleanup(lease)?;
        }
        self.snapshot = snapshot;
        self.fence = None;
        Ok(())
    }

    fn restore_login(
        &self,
        lease: &impl CredentialLease,
        login: &Login,
        generation: u64,
    ) -> Result<AccountSnapshot, AuthError> {
        self.check_binding(login)?;
        if login.client_id.as_deref() != Some(&self.config.client_id) {
            return Err(AuthError::CredentialRecovery);
        }
        let access = login.read_access(lease)?;
        let refresh = login.read_refresh(lease)?;
        if contains_credential(&login.issuer, &login.subject, &access, refresh.as_deref()) {
            return Err(AuthError::CredentialRecovery);
        }
        if login.issuer != self.config.issuer {
            return Err(AuthError::CorruptSession);
        }
        // The committed slot identifies the inactive pair to retry on each restore.
        let mut kb = [0u8; 32];
        for refresh in [false, true] {
            let key = slot_key(&mut kb, refresh, &login.access_secret, 1 - login.slot);
            let res = match lease.read_credential(key).map_err(AuthError::from) {
                Ok(None) => continue,
                Err(e @ (AuthError::Locked | AuthError::StorageIndeterminate)) => Err(e),
                _ => write_confirmed(lease, key, None),
            };
            if let Err(e @ (AuthError::Locked | AuthError::StorageIndeterminate)) = res {
                return Err(e);
            }
        }
        Ok(login.snapshot(generation))
    }

    /// Whether the committed record moved since this controller last read it: another
    /// controller over the same store signed out, or signed in again, even as the same
    /// subject. When it moved, the snapshot follows it and its generation rises. Never waits:
    /// a lease another holder has answers `StorageBusy` and changes nothing. A store that
    /// cannot be read publishes its state, locked or unavailable, until a read succeeds.
    pub fn try_follow_store(&mut self) -> Result<bool, AuthError> {
        let lease = match self.backend.try_lease() {
            Err(SecretError::Busy) => return Err(AuthError::StorageBusy),
            lease => lease.map_err(AuthError::from),
        };
        let (raw, lease) = lease
            .and_then(|l| Ok((read_raw_record(&l)?, l)))
            .inspect_err(|&e| self.publish_load_error(e))?;
        if self.load_error.is_none() && raw == self.stored_raw {
            return Ok(false);
        }
        let stored = raw
            .as_deref()
            .map(parse_record)
            .transpose()
            .inspect_err(|&e| self.publish_load_error(e))?;
        if stored == self.stored && self.load_error.is_none() {
            self.stored_raw = raw;
            return Ok(false);
        }
        self.load_under(Ok(&lease))?;
        Ok(true)
    }

    /// The persisted revision of the committed record as this controller last read or wrote
    /// it: a sign-in or a sign-out raises it, whichever handle or process writes it, and a
    /// refresh keeps it.
    pub fn committed(&self) -> u64 {
        self.revision()
    }

    pub fn retry_unlock(&mut self) -> Result<&AccountSnapshot, AuthError> {
        if self.load_error.is_some() || self.fence.is_some() || self.pending_cleanup().is_some() {
            return self.load_initial();
        }
        Ok(&self.snapshot)
    }

    pub fn begin_sign_in(&mut self) -> Result<PendingAuthRequest, AuthError> {
        if let Some(Pending {
            exchange: Exchange::Exchanged { expires_at, .. },
            ..
        }) = &self.pending
        {
            match self.check_expiry(*expires_at) {
                Err(AuthError::ExpiredToken) => self.pending = None,
                result => result?,
            }
        }
        if self.pending.is_some() {
            return Err(AuthError::SignInInProgress);
        }
        self.ready()?;
        if self.pending_cleanup().is_some() {
            return Err(AuthError::CredentialCleanup);
        }
        let revision = self.check_current(&self.backend.lease()?)?;
        let mut bytes = [0; 64];
        getrandom::fill(&mut bytes).map_err(|_| AuthError::RandomUnavailable)?;
        let nonce_generation = u64::from_ne_bytes(bytes[56..].try_into().unwrap());
        let verifier = URL_SAFE_NO_PAD.encode(&bytes[..32]);
        let state = URL_SAFE_NO_PAD.encode(&bytes[32..56]);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        let mut authorize_url = self.endpoints.authorization.clone();
        let mut query = authorize_url.query_pairs_mut();
        query.extend_pairs([
            ("response_type", "code"),
            ("client_id", &self.config.client_id),
            ("redirect_uri", &self.config.callback_uri),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
        ]);
        if !self.config.scopes.is_empty() {
            query.append_pair("scope", &self.config.scopes.join(" "));
        }
        drop(query);
        self.pending = Some(Pending {
            id: nonce_generation,
            revision,
            state: state.clone(),
            exchange: Exchange::Awaiting(verifier),
        });
        Ok(PendingAuthRequest {
            authorize_url: authorize_url.into(),
            state,
            nonce_generation,
        })
    }

    /// Release the authorization request for a browser that closed before exchange.
    /// Returns whether that generation was still awaiting its callback.
    pub fn cancel_sign_in(&mut self, nonce_generation: u64) -> bool {
        self.pending
            .take_if(|p| p.id == nonce_generation && matches!(p.exchange, Exchange::Awaiting(_)))
            .is_some()
    }

    pub fn complete_callback(&mut self, id: u64, url: &str) -> Result<AuthOutcome, AuthError> {
        self.complete_callback_with(id, url, |a, b| bool::from(a.as_bytes().ct_eq(b.as_bytes())))
    }

    fn complete_callback_with(
        &mut self,
        nonce_generation: u64,
        callback_url: &str,
        state_matches: impl FnOnce(&str, &str) -> bool,
    ) -> Result<AuthOutcome, AuthError> {
        if let Some(error) = self.load_error {
            if let Some(p) = &self.pending {
                if let (true, Exchange::Exchanged { expires_at, .. }) =
                    (p.id == nonce_generation, &p.exchange)
                {
                    self.check_expiry(*expires_at)
                        .inspect_err(|_| self.pending = None)?;
                }
            }
            return Err(error);
        }
        if self.pending.as_ref().ok_or(AuthError::NoPendingSignIn)?.id != nonce_generation {
            return Err(AuthError::StaleSignIn);
        }
        let mut pending = self.pending.take().unwrap();
        let code = callback_code(
            callback_url,
            &self.endpoints.callback,
            &pending.state,
            &self.config.issuer,
            state_matches,
        );
        match &pending.exchange {
            Exchange::Awaiting(verifier) => {
                let code = code?;
                let check = self.backend.lease().map_err(AuthError::from).and_then(|l| {
                    (self.check_current(&l)? == pending.revision)
                        .then_some(())
                        .ok_or(AuthError::StaleGeneration)
                });
                if let Err(error) = check {
                    if retryable_storage(error) {
                        self.pending = Some(pending);
                    }
                    return Err(error);
                }
                let (tokens, expires_at) = match self.exchange(&code, verifier) {
                    Ok(reply) => reply,
                    Err(error) => {
                        if matches!(error, AuthError::TokenTransport | AuthError::TokenHttp(_))
                            && error.detail().2
                        {
                            self.pending = Some(pending);
                        }
                        return Err(error);
                    }
                };
                pending.exchange = Exchange::Exchanged {
                    code,
                    tokens,
                    expires_at,
                };
            }
            Exchange::Exchanged {
                code: accepted,
                expires_at,
                ..
            } if code.as_ref() != Ok(accepted) => {
                self.check_expiry(*expires_at)?;
                self.pending = Some(pending);
                return Err(code.err().unwrap_or(AuthError::InvalidCallback));
            }
            Exchange::Exchanged { .. } => {}
        }

        let Exchange::Exchanged {
            tokens, expires_at, ..
        } = &pending.exchange
        else {
            unreachable!("the token exchange precedes lease acquisition");
        };
        self.check_expiry(*expires_at)?;
        let mut write_attempted = false;
        let result = (|| {
            let lease = self.backend.lease()?;
            if pending.revision != self.check_current(&lease)? {
                return Err(AuthError::StaleGeneration);
            }
            self.check_expiry(*expires_at)?;
            self.commit_login(&lease, tokens, *expires_at, &mut write_attempted)
        })();
        if !write_attempted && result.as_ref().is_err_and(|&e| retryable_storage(e)) {
            self.check_expiry(*expires_at)?;
            self.pending = Some(pending);
        }
        result
    }

    fn exchange(
        &self,
        code: &str,
        verifier: &str,
    ) -> Result<(TokenFields, Option<Deadline>), AuthError> {
        let form = form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("grant_type", "authorization_code"),
                ("client_id", &self.config.client_id),
                ("redirect_uri", &self.config.callback_uri),
                ("code", code),
                ("code_verifier", verifier),
            ])
            .extend_pairs(self.endpoints.resource())
            .finish();
        let started_at = self.unix_time();
        let TokenResponse(tokens, received) =
            self.transport.exchange(&self.endpoints.token, &form)?;
        let started_at = received.map_or(started_at, Ok);
        if tokens.expires_in == Some(0) {
            return Err(AuthError::ExpiredToken);
        }
        let expires_at = tokens
            .expires_in
            .map(|s| Deadline::from_lifetime(started_at?, s))
            .transpose()?;
        if contains_credential(&tokens.issuer, &tokens.subject, code, Some(verifier)) {
            return Err(AuthError::InvalidTokenResponse);
        }
        if tokens.issuer != self.config.issuer {
            return Err(AuthError::IssuerMismatch);
        }
        Ok((tokens, expires_at))
    }

    fn commit_login(
        &mut self,
        lease: &impl CredentialLease,
        tokens: &TokenFields,
        expires_at: Option<Deadline>,
        write_attempted: &mut bool,
    ) -> Result<AuthOutcome, AuthError> {
        let rev = next_generation(self.snapshot.generation.max(self.revision()))?;
        let previous = self.stored.as_ref().and_then(Stored::login);
        if let Some(previous) = previous {
            let access = previous.read_access(lease)?;
            let refresh = previous.read_refresh(lease)?;
            if contains_credential(&tokens.issuer, &tokens.subject, &access, refresh.as_deref()) {
                return Err(AuthError::InvalidTokenResponse);
            }
        }
        let slot = previous.map_or(0, |login| 1 - login.slot);
        let replacing = previous.is_some();
        let login = Login {
            v: VERSION,
            access_secret: self.config.access_secret.clone(),
            slot,
            rev,
            expires_at,
            issuer: tokens.issuer.clone(),
            subject: tokens.subject.clone(),
            client_id: Some(self.config.client_id.clone()),
            refresh_hash: tokens.refresh_token.as_deref().map(token_hash),
            turn: 0,
        };
        let (mut ab, mut rb) = ([0u8; 32], [0u8; 32]);
        let access_key = slot_key(&mut ab, false, &login.access_secret, login.slot);
        let refresh_key = slot_key(&mut rb, true, &login.access_secret, login.slot);
        let inactive_access = lease.read_credential(access_key)?;
        let inactive_refresh = lease.read_credential(refresh_key)?;
        let inactive_access = inactive_access
            .as_deref()
            .map(|v| v.split_once('\n').map_or(v, |(_, b)| b));
        for token in [inactive_access, inactive_refresh.as_deref()]
            .into_iter()
            .flatten()
        {
            if !token.is_empty() && contains_credential(&login.issuer, &login.subject, token, None)
            {
                return Err(AuthError::InvalidTokenResponse);
            }
        }
        let snapshot = login.snapshot(rev);
        let raw = encode(&login)?;
        // The access slot binds the metadata even when refresh is absent.
        let access = tagged_access(&raw, &tokens.access_token);
        // The tombstone makes the first staged pair discoverable after a crash.
        let rollback = if !replacing {
            let record = self.tombstone(rev, vec![slot]);
            let tombstone_raw = encode(&record)?;
            let committed = self.commit_record(lease, Some(&tombstone_raw), Fence::Record);
            *write_attempted = matches!(committed, Ok(()) | Err(AuthError::StorageIndeterminate));
            committed?;
            self.stored_raw = Some(tombstone_raw);
            Some(self.stored.replace(Stored::SignedOut(record)))
        } else {
            None
        };
        let staged = write_confirmed(lease, access_key, Some(&access));
        *write_attempted |= matches!(staged, Ok(()) | Err(AuthError::StorageIndeterminate));
        let fence_if = |res: Result<(), AuthError>, fence: &mut Option<Fence>| {
            res.inspect_err(|_| {
                if rollback.is_some() {
                    *fence = Some(Fence::Record);
                }
            })
        };
        fence_if(staged, &mut self.fence)?;
        fence_if(
            write_confirmed(lease, refresh_key, tokens.refresh_token.as_deref()),
            &mut self.fence,
        )?;
        let mut expiry = Ok(());
        let installed = lease.write_credential_if(SESSION, Some(&raw), &mut || {
            expiry = self.check_expiry(expires_at);
            expiry.is_ok()
        });
        if installed == Ok(false) {
            clear_slot(lease, &login.access_secret, slot)?;
            if let Some(previous) = rollback {
                let raw = previous.as_ref().map(encode).transpose()?;
                self.commit_record(lease, raw.as_deref(), Fence::Record)?;
                self.stored = previous;
                self.stored_raw = raw;
            }
            return Err(expiry.err().unwrap_or(AuthError::Storage));
        }
        fence_if(
            self.confirm_record(lease, installed.map(|_| ()), Fence::Record),
            &mut self.fence,
        )?;
        self.snapshot = snapshot;
        self.stored = Some(Stored::Login(login));
        self.stored_raw = Some(raw);
        if replacing {
            let _ = clear_slot(lease, &self.config.access_secret, 1 - slot);
        }
        Ok(AuthOutcome::success("signed_in"))
    }

    fn commit_record(
        &mut self,
        lease: &impl CredentialLease,
        raw: Option<&str>,
        fence: Fence,
    ) -> Result<(), AuthError> {
        self.confirm_record(lease, lease.write_credential(SESSION, raw), fence)
    }

    fn confirm_record(
        &mut self,
        lease: &impl CredentialLease,
        written: Result<(), SecretError>,
        fence: Fence,
    ) -> Result<(), AuthError> {
        confirm_write(lease, written).inspect_err(|error| {
            if *error == AuthError::StorageIndeterminate {
                self.fence = Some(fence);
            }
        })
    }

    fn tombstone(&self, rev: u64, cleanup: Vec<u8>) -> Tombstone {
        Tombstone {
            v: VERSION,
            state: State::SignedOut,
            rev,
            access_secret: self.config.access_secret.clone(),
            cleanup,
        }
    }

    fn ready(&self) -> Result<(), AuthError> {
        match self.load_error {
            Some(error) => Err(error),
            None if self.fence.is_some() => Err(AuthError::StaleGeneration),
            None => Ok(()),
        }
    }

    fn revision(&self) -> u64 {
        self.stored.as_ref().map_or(0, Stored::revision)
    }

    fn check_current(&self, lease: &impl CredentialLease) -> Result<u64, AuthError> {
        let raw = read_raw_record(lease)?;
        let ok =
            raw == self.stored_raw || raw.as_deref().map(parse_record).transpose()? == self.stored;
        ok.then_some(self.revision())
            .ok_or(AuthError::StaleGeneration)
    }

    fn check_binding(&self, login: &Login) -> Result<(), AuthError> {
        (login.access_secret == self.config.access_secret)
            .then_some(())
            .ok_or(AuthError::CredentialRecovery)
    }

    fn pending_cleanup(&self) -> Option<&Tombstone> {
        self.stored
            .as_ref()?
            .tombstone()
            .filter(|r| !r.cleanup.is_empty())
    }

    fn tombstone_matches(stored: Option<&Stored>, rev: u64, access_secret: &str) -> bool {
        stored
            .and_then(Stored::tombstone)
            .is_some_and(|r| r.rev == rev && r.access_secret == access_secret)
    }

    fn finish_cleanup(&mut self, lease: &impl CredentialLease) -> Result<(), AuthError> {
        let Some(Stored::SignedOut(tombstone)) = &mut self.stored else {
            return Ok(());
        };
        let (mut updated, mut locked) = (tombstone.clone(), false);
        updated.cleanup.retain(|&slot| {
            let result = clear_slot(lease, &updated.access_secret, slot);
            locked |= result == Err(AuthError::Locked);
            result.is_err()
        });
        if locked {
            return Err(AuthError::Locked);
        }
        if updated.cleanup != tombstone.cleanup {
            let raw = encode(&updated)?;
            write_confirmed(lease, SESSION, Some(&raw)).map_err(|e| {
                if e == AuthError::Locked {
                    e
                } else {
                    AuthError::CredentialCleanup
                }
            })?;
            *tombstone = updated;
            self.stored_raw = Some(raw);
        }
        tombstone
            .cleanup
            .is_empty()
            .then_some(())
            .ok_or(AuthError::CredentialCleanup)
    }

    pub fn sign_out(&mut self) -> Result<AuthOutcome, AuthError> {
        let attempted = match self.fence {
            Some(Fence::SignOut(rev)) => Some(rev),
            _ => None,
        };
        let retry = attempted
            .map(|rev| (rev, self.config.access_secret.as_str()))
            .or_else(|| {
                self.pending_cleanup()
                    .map(|r| (r.rev, r.access_secret.as_str()))
            });
        let lease = self.backend.lease()?;
        if self.fence.is_some() || retry.is_some() {
            lease.confirm_durability()?;
        }
        let raw = read_raw_record(&lease)?;
        let stored = raw.as_deref().map(parse_record).transpose()?;
        if retry.is_some_and(|(rev, b)| Self::tombstone_matches(stored.as_ref(), rev, b)) {
            self.stored = stored;
            self.stored_raw = raw;
            return self.publish_sign_out(&lease);
        }
        if let Some(login) = stored.as_ref().and_then(Stored::login) {
            self.check_binding(login)?;
        }
        let known = self.recovery.as_ref().or(self.stored.as_ref());
        if stored.as_ref() != known && !refreshed(known, stored.as_ref()) {
            return Err(AuthError::StaleGeneration);
        }
        let rev = match attempted {
            Some(rev) => rev,
            None => next_generation(
                self.snapshot
                    .generation
                    .max(stored.as_ref().map_or(0, Stored::revision)),
            )?,
        };
        let tombstone = self.tombstone(rev, vec![0, 1]);
        let raw = encode(&tombstone)?;
        self.commit_record(&lease, Some(&raw), Fence::SignOut(rev))
            .inspect_err(|&e| {
                if e == AuthError::StorageIndeterminate {
                    self.pending = None;
                }
            })?;
        self.stored = Some(Stored::SignedOut(tombstone));
        self.stored_raw = Some(raw);
        self.publish_sign_out(&lease)
    }

    fn publish_sign_out(&mut self, lease: &impl CredentialLease) -> Result<AuthOutcome, AuthError> {
        self.recovery = None;
        self.snapshot.generation = self.revision();
        self.pending = None;
        self.load_error = None;
        self.fence = None;
        self.finish_cleanup(lease)
            .inspect_err(|&e| self.publish_load_error(e))?;
        self.snapshot = AccountSnapshot::empty(AccountState::SignedOut, self.revision());
        Ok(AuthOutcome::success("signed_out"))
    }

    /// The native request carrier sends this credential in its header.
    pub fn read_secret_for_header(&self, name: &str) -> Result<Option<String>, AuthError> {
        self.read_header(name, || self.backend.lease())
    }

    /// [`Self::read_secret_for_header`] without waiting for the store's lease: `StorageBusy`
    /// at once while another holder has it.
    pub fn try_read_secret_for_header(&self, name: &str) -> Result<Option<String>, AuthError> {
        self.read_header(name, || self.backend.try_lease())
    }

    fn read_header<L: CredentialLease>(
        &self,
        name: &str,
        lease: impl FnOnce() -> Result<L, SecretError>,
    ) -> Result<Option<String>, AuthError> {
        self.ready()?;
        let login = self.stored.as_ref().and_then(Stored::login);
        let Some(login) = login.filter(|_| name == self.config.access_secret) else {
            return Ok(None);
        };
        let lease = lease()?;
        self.check_current(&lease)?;
        self.check_expiry(login.expires_at)?;
        let access = login.read_access(&lease)?;
        self.check_expiry(login.expires_at)?;
        Ok(Some(access))
    }

    fn unix_time(&self) -> Result<Duration, AuthError> {
        #[cfg(test)]
        if let Some(clock) = self.test_clock {
            return Ok(clock());
        }
        refresh::unix_now()
    }

    fn check_expiry(&self, expires_at: Option<Deadline>) -> Result<(), AuthError> {
        match expires_at {
            Some(e) if self.unix_time()? >= e.elapsed().ok_or(AuthError::CorruptSession)? => {
                Err(AuthError::ExpiredToken)
            }
            _ => Ok(()),
        }
    }
}

/// Whether `next` is `previous` refreshed: the same login, under the same revision.
fn refreshed(previous: Option<&Stored>, next: Option<&Stored>) -> bool {
    previous
        .and_then(Stored::login)
        .zip(next.and_then(Stored::login))
        .is_some_and(|(a, b)| refresh::same_login(a, b))
}

fn encode(stored: &impl Serialize) -> Result<String, AuthError> {
    serde_json::to_string(stored).map_err(|_| AuthError::CorruptSession)
}

/// The persisted revision of the committed record, read under `lease`; 0 when there is none.
pub fn committed_revision(lease: &impl CredentialLease) -> Result<u64, AuthError> {
    let Some(raw) = read_raw_record(lease)? else {
        return Ok(0);
    };
    if let Ok(login) = serde_json::from_str::<Login<BorrowStr<'_>>>(&raw) {
        return (login.is_valid() && login.rev != 0)
            .then_some(login.rev)
            .ok_or(AuthError::CorruptSession);
    }
    parse_record(&raw).map(|s| s.revision())
}

fn read_raw_record(b: &impl CredentialLease) -> Result<Option<String>, AuthError> {
    b.read_credential(SESSION).map_err(|e| match e {
        SecretError::InvalidData(_) => AuthError::CorruptSession,
        error => error.into(),
    })
}

fn parse_record(raw: &str) -> Result<Stored, AuthError> {
    let stored = serde_json::from_str::<Login>(raw)
        .map(Stored::Login)
        .or_else(|_| serde_json::from_str::<Tombstone>(raw).map(Stored::SignedOut))
        .map_err(|_| AuthError::CorruptSession)?;
    let valid = match &stored {
        Stored::Login(login) => login.is_valid(),
        Stored::SignedOut(r) => {
            r.v == VERSION
                && check_app_name(&r.access_secret).is_ok()
                && matches!(r.cleanup.as_slice(), [] | [0] | [1] | [0, 1])
        }
    };
    (valid && stored.revision() != 0)
        .then_some(stored)
        .ok_or(AuthError::CorruptSession)
}

fn read_record(b: &impl CredentialLease) -> Result<Option<Stored>, AuthError> {
    read_raw_record(b)?.as_deref().map(parse_record).transpose()
}

fn retryable_storage(error: AuthError) -> bool {
    use AuthError::*;
    matches!(
        error,
        Locked | Storage | StorageUnavailable | StorageBusy | StorageIndeterminate
    )
}

fn write_confirmed(b: &impl CredentialLease, k: &str, v: Option<&str>) -> Result<(), AuthError> {
    confirm_write(b, b.write_credential(k, v))
}

fn confirm_write(b: &impl CredentialLease, w: Result<(), SecretError>) -> Result<(), AuthError> {
    match w {
        Err(SecretError::DurabilityUnknown(_)) => b
            .confirm_durability()
            .map_err(|_| AuthError::StorageIndeterminate),
        result => result.map_err(AuthError::from),
    }
}

fn token_hash_hex(token: &str) -> [u8; 64] {
    hex_digest(&Sha256::digest(token.as_bytes()))
}

fn token_hash(token: &str) -> String {
    String::from_utf8(token_hash_hex(token).to_vec()).expect("hex")
}

fn tagged_access(metadata: &str, access: &str) -> String {
    let mut h = Sha256::new();
    for part in [metadata, "\n", access] {
        h.update(part.as_bytes());
    }
    let tag = hex_digest(&h.finalize());
    [std::str::from_utf8(&tag).expect("hex"), "\n", access].concat()
}

fn access_tag_hex_for(login: &Login, access: &str) -> Result<[u8; 64], AuthError> {
    let mut h = Sha256::new();
    serde_json::to_writer(&mut h, login).map_err(|_| AuthError::CorruptSession)?;
    Ok(hex_digest(
        &h.chain_update(b"\n").chain_update(access).finalize(),
    ))
}

fn callback_code(
    raw: &str,
    expected: &Url,
    state: &str,
    issuer: &str,
    state_matches: impl FnOnce(&str, &str) -> bool,
) -> Result<String, AuthError> {
    let url = parse_callback(raw)
        .filter(|u| u[..url::Position::AfterPath] == expected[..url::Position::AfterPath])
        .ok_or(AuthError::InvalidCallback)?;
    let mut fields = BTreeMap::new();
    for (name, value) in url.query_pairs() {
        if fields.insert(name, value).is_some() {
            return Err(AuthError::InvalidCallback);
        }
    }
    if expected
        .query_pairs()
        .any(|(n, v)| fields.get(&n) != Some(&v))
    {
        return Err(AuthError::InvalidCallback);
    }
    let received = fields.get("state").ok_or(AuthError::StateMismatch)?;
    if !state_matches(state, received) {
        return Err(AuthError::StateMismatch);
    }
    if fields.get("iss").is_some_and(|v| v != issuer) {
        return Err(AuthError::IssuerMismatch);
    }
    if let Some(error) = fields.get("error") {
        return Err(match error.as_ref() {
            "access_denied" => AuthError::AccessDenied,
            _ => AuthError::AuthorizationRefused,
        });
    }
    fields
        .remove("code")
        .filter(|c| !c.is_empty())
        .map(|c| c.into_owned())
        .ok_or(AuthError::InvalidCallback)
}

fn next_generation(current: u64) -> Result<u64, AuthError> {
    current.checked_add(1).ok_or(AuthError::GenerationExhausted)
}

#[path = "refresh.rs"]
mod refresh;
pub use refresh::{Commit, Prepared, Refresh, RefreshCompletion, RefreshRequest, Refreshed};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
