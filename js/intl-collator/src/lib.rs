//! Opt-in `Intl.Collator` / `localeCompare` catalogue reading `icu-collator.postcard`
//! through `exact-js-intl-catalogue`'s `PostcardBlobProvider` (LLP 1198 D4; P9 pay-for-what-you-use).
//!
//! Separated from `exact-js-intl-catalogue` so apps that do not reach `Intl.Collator` or
//! `localeCompare` pay 0 B for UCA collation code and weights.
#![forbid(unsafe_code)]

use exact_js_intl_catalogue::{BoundedCache, PostcardBlobProvider};
use icu_collator::options::{CollatorOptions as IcuOptions, Strength};
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{Collator, CollatorPreferences};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CollatorSensitivity {
    Base,
    Accent,
    Case,
    Variant,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CollatorOptions {
    pub sensitivity: CollatorSensitivity,
    pub numeric: bool,
}

impl Default for CollatorOptions {
    fn default() -> Self {
        Self {
            sensitivity: CollatorSensitivity::Variant,
            numeric: false,
        }
    }
}

/// Cached `Intl.Collator` catalogue backed by `icu-collator.postcard`.
pub struct CollatorCatalogue {
    provider: PostcardBlobProvider,
    cache: BoundedCache<(String, CollatorOptions), Collator>,
    formatter_builds: u64,
}

impl CollatorCatalogue {
    pub fn from_postcard(bytes: &[u8]) -> Result<Self, String> {
        let provider = PostcardBlobProvider::from_bytes(bytes)?;
        Ok(Self {
            provider,
            cache: BoundedCache::default(),
            formatter_builds: 0,
        })
    }

    /// Counted W10 metric: total `Collator` constructions performed on cache misses.
    pub fn formatter_builds(&self) -> u64 {
        self.formatter_builds
    }

    /// Current number of cached collators (strictly bounded by [`exact_js_intl_catalogue::MAX_FORMATTER_CACHE_ENTRIES`]).
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    pub fn compare(
        &mut self,
        locale_tag: &str,
        options: &CollatorOptions,
        a: &str,
        b: &str,
    ) -> Result<Ordering, String> {
        let coll = self
            .cache
            .get_or_try_insert_locale(locale_tag, options, |locale| {
                let mut prefs = CollatorPreferences::from(locale);
                if options.numeric {
                    prefs.numeric_ordering = Some(CollationNumericOrdering::True);
                }
                let mut opts = IcuOptions::default();
                opts.strength = Some(match options.sensitivity {
                    CollatorSensitivity::Base => Strength::Primary,
                    CollatorSensitivity::Accent => Strength::Secondary,
                    CollatorSensitivity::Case => Strength::Tertiary,
                    CollatorSensitivity::Variant => Strength::Quaternary,
                });
                let coll = Collator::try_new_with_buffer_provider(&self.provider, prefs, opts)
                    .map_err(|e| format!("Collator({locale_tag}): {e}"))?;
                self.formatter_builds += 1;
                Ok(coll)
            })?;
        Ok(coll.as_borrowed().compare(a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_invalid_collator_blob_is_refused() {
        assert!(CollatorCatalogue::from_postcard(b"NOT_ICU").is_err());
    }
}
