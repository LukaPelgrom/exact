//! The account link's start (LLP 1172.026 §1.2): an account envelope in its account's own
//! directory. A product with no account partition never names this module, so it links none
//! of it, its refusal included.
use super::*;

/// Why an account's directory refuses an installation envelope: its rows have no account.
pub(super) const INSTALLATION: &str =
    "it declares no account partition, and an account's directory holds only an account's collection";

/// One account's origin directory, `<base>/Accounts/<account_key>/Origin`
/// ([`account_directory`]): the directory an account envelope starts in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountDirectory(PathBuf);

impl AccountDirectory {
    /// The account `account_key`'s directory under `base`, touching no file.
    pub fn new(base: &Path, account_key: &str) -> Result<Self, StartRefused> {
        account_directory(base, account_key).map(Self)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

/// [`start_admitted`] of an account envelope in its account's directory. The envelope's
/// account sources are the host's, so they are not refused; an installation envelope is
/// refused here, before any file, since its rows have no account.
#[allow(clippy::too_many_arguments)]
pub fn start_account<D, F, E, S: SelectCollection>(
    plan: CollectionPlan,
    links: ProductLinks<S>,
    account: AccountDirectory,
    directory: F,
    catalog: Catalog,
    silent: Duration,
    wake: impl Fn() + Send + Sync + 'static,
    open: impl FnOnce(Launched, S::Checked) -> Result<E, String> + 'static,
) -> Result<Starting<E>, StartRefused>
where
    D: StoreDirectory,
    F: FnOnce() -> D + Send + 'static,
    E: Collection,
    S::Checked: 'static,
{
    start_partition::<true, _, _, _, _>(
        plan, links, account.0, directory, catalog, silent, wake, open,
    )
}
