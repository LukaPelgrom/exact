//! The collection entries the build selected from the product's plan (LLP 1172.026.006 §6).
//!
//! A default-order origin starts with the flat reader and entries
//! ([`super::start_with_registry`]). The build compiles this archive with `projected-order`
//! only for an origin whose declared order differs from ascending primary key: that start
//! reads the envelope with the projected reader and supplies the projected fold, window
//! checks and the writer's projected store entries. A product of the other selection links
//! none of them, and a plan that disagrees with the selection, or with the clock entries the
//! generated product binds, is refused before the lease.
pub(crate) use super::start_with_registry as start;

#[cfg(all(test, not(feature = "startup-probe")))]
use super::*;

/// The projected selection's entries, read and checked as the engine and writer read them.
#[cfg(all(test, not(feature = "startup-probe")))]
pub(crate) const PROJECTED: CollectionLinks = CollectionLinks::FLAT.with_projected_order();

/// [`super::start_with_registry`] for a product whose plan declares a projected order.
#[cfg(all(test, not(feature = "startup-probe")))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn projected(
    selection: CollectionLinks,
    envelope: Vec<u8>,
    path: PathBuf,
    session: u64,
    platform: Box<dyn StyledPlatform>,
    viewport: Viewport,
    silent: Duration,
    wake: Box<dyn Fn() + Send + Sync>,
    registry: impl FnOnce() -> Product,
) -> Result<Starting<OriginEngine>, StartRefused> {
    let plan = selection
        .decode(&envelope, Admission::Open)
        .map_err(|error| StartRefused::envelope(&path, error))?;
    let name = plan.declaration().name.clone();
    let mut product = registry();
    // A mismatched selection takes precedence over missing registry entries.
    selection.select(plan).map_err(|_| StartRefused {
        why: Why::product_links(&name),
        name,
        path: path.clone(),
    })?;
    product.select_projected(selection);
    start_with_registry(
        envelope,
        path,
        session,
        platform,
        viewport,
        silent,
        wake,
        || product,
    )
}
