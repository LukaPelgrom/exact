//! Compare portable iOS executable names with the file system spelling used by codesign.
#![cfg(target_os = "macos")]

use core_foundation::base::TCFType;
use core_foundation::string::{
    CFString, CFStringCreateWithCharacters, CFStringGetFileSystemRepresentation,
};
use exact_toolchain_api::macho::ios_signing_name;
use icu_normalizer::properties::CanonicalCombiningClassMapBorrowed;

fn check(name: &str) {
    // Starting with UTF-16 units preserves a leading U+FEFF as part of the name.
    let units: Vec<_> = name.encode_utf16().collect();
    let mut bytes = [0xffu8; 64];
    // Core Foundation copies the units. Both buffers live through the calls with their
    // exact lengths. The wrapper owns the newly created string.
    let ok = unsafe {
        let string = CFString::wrap_under_create_rule(CFStringCreateWithCharacters(
            std::ptr::null(),
            units.as_ptr(),
            units.len() as _,
        ));
        CFStringGetFileSystemRepresentation(
            string.as_concrete_TypeRef(),
            bytes.as_mut_ptr().cast(),
            bytes.len() as _,
        )
    };
    assert_ne!(ok, 0, "{name:?}");
    let portable = ios_signing_name(name);
    let actual = portable.as_bytes();
    assert_eq!(actual, &bytes[..actual.len()], "{name:?}");
    // A lone NUL is itself the terminator and cannot name a file.
    if name != "\0" {
        assert_eq!(bytes[actual.len()], 0, "{name:?}");
    }
}

#[test]
fn scalar_spellings() {
    for scalar in '\0'..=char::MAX {
        check(scalar.encode_utf8(&mut [0; 4]));
    }
}

#[test]
fn combining_marks() {
    let classes = CanonicalCombiningClassMapBorrowed::new();
    // Include the enclosing marks with class zero between U+20D0 and U+20F0 too.
    let marks: Vec<_> = ('\0'..=char::MAX)
        .filter(|&c| classes.get_u8(c) != 0 || ('\u{20d0}'..='\u{20f0}').contains(&c))
        .collect();
    // A precomposed starter contributes its own mark before the following pair.
    std::thread::scope(|scope| {
        for prefix in ["", "a", "à", "é", "ạ"] {
            let marks = &marks;
            scope.spawn(move || {
                for first in marks {
                    check(&format!("{prefix}{first}"));
                    for second in marks {
                        check(&format!("{prefix}{first}{second}"));
                    }
                }
            });
        }
    });
}
