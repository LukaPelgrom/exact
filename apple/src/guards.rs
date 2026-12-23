// Boundary calls have different idle, stale and refusal values. Keep each
// fallback at its call site and evaluate it only when the guard fails.
macro_rules! let_or_return {
    ($pattern:pat = $value:expr $(=> $fallback:expr)?) => {
        let $pattern = $value else {
            return $($fallback)?;
        };
    };
}

macro_rules! return_if {
    ($condition:expr $(=> $fallback:expr)?) => {
        if $condition {
            return $($fallback)?;
        }
    };
}
