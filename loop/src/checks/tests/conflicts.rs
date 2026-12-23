//! Added marker pairs are refused through the gate's revision checks.
use super::*;
use crate::Finding;

const BLOCK: &str = "<<<<<<< current\nleft\n=======\nright\n>>>>>>> incoming\n";

fn markers(repo: &Repo, change: impl FnOnce(&Repo)) -> Vec<Finding> {
    let failures = super::format::revision_refusals(repo, change);
    assert!(!failures.iter().any(|f| f.unit == "revision:discovery"), "{failures:?}");
    failures.into_iter().filter(|f| f.unit == "revision:conflict-marker").collect()
}

#[test]
fn seeded_non_rust_files_cannot_hide_added_conflicts() {
    let repo = Repo::new();
    let found = markers(&repo, |r| {
        for file in ["leaf/new.md", "leaf/src/new.rs", "leaf/new.toml", "leaf/unknown"] {
            r.write(file, &format!("title\n{BLOCK}"));
        }
    });
    assert_eq!(found.len(), 12, "{found:?}");
    for file in ["leaf/new.md", "leaf/src/new.rs", "leaf/new.toml", "leaf/unknown"] {
        for line in [2, 4, 6] {
            let reason = found.iter().find(|f| f.reason.starts_with(&format!("{file}:{line}:")));
            assert!(reason.is_some_and(|f| f.reason.contains("resolve the conflict")), "{found:?}");
        }
    }
}

/// Git writes a name with a byte past ASCII C-quoted unless told not to
/// (`core.quotePath`); such a name, added or edited, is read like any other.
#[test]
fn seeded_non_ascii_names_cannot_hide_added_conflicts() {
    let repo = Repo::new();
    let edited = "leaf/Tokens \u{2014} Dark.md";
    repo.write(edited, "title\n");
    repo.commit();
    let found = markers(&repo, |r| {
        r.write(edited, &format!("title\n{BLOCK}"));
        r.write("leaf/caf\u{e9}.json", &format!("title\n{BLOCK}"));
        r.write("leaf/with space \u{e9}.txt", &format!("title\n{BLOCK}"));
    });
    assert_eq!(found.len(), 9, "{found:?}");
    for file in [edited, "leaf/caf\u{e9}.json", "leaf/with space \u{e9}.txt"] {
        assert!(found.iter().any(|f| f.reason.starts_with(&format!("{file}:2:"))), "{found:?}");
    }
}

#[test]
fn seeded_old_lines_cannot_make_this_changes_markers() {
    let repo = Repo::new();
    repo.write("leaf/old.md", BLOCK);
    repo.write("leaf/untouched.md", BLOCK);
    repo.write("leaf/removed.toml", BLOCK);
    repo.write("leaf/split.txt", "<<<<<<< old\n");
    repo.commit();
    let found = markers(&repo, |r| {
        r.write("leaf/old.md", &format!("{BLOCK}new paragraph\n"));
        r.write("leaf/removed.toml", "replacement\n");
        r.write("leaf/split.txt", "<<<<<<< old\n>>>>>>> new\n");
        r.write("leaf/unrelated.md", "new paragraph\n");
    });
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn seeded_adjacent_three_kind_requirement_misses_separate_hunks() {
    let repo = Repo::new();
    let between = "unchanged\n".repeat(12);
    repo.write("leaf/separate.md", &between);
    repo.commit();
    let found = markers(&repo, |r| {
        r.write("leaf/separate.md", &format!("<<<<<<< current\n{between}>>>>>>> incoming\n"));
        r.write(
            "leaf/diff3.txt",
            "<<<<<<< current\nours\n||||||| base\nbase\n=======\ntheirs\n>>>>>>> incoming\n",
        );
    });
    assert_eq!(found.len(), 6, "{found:?}");
    assert!(found.iter().any(|f| f.reason.starts_with("leaf/separate.md:14:")), "{found:?}");
    assert!(found.iter().any(|f| f.reason.starts_with("leaf/diff3.txt:3:")), "{found:?}");
}

#[test]
fn setext_and_literal_marker_examples_pass_without_an_added_pair() {
    let repo = Repo::new();
    let found = markers(&repo, |r| {
        r.write("leaf/setext.md", "Heading\n=======\n");
        // Marker fixtures use quoted or indented lines, so they are not unresolved blocks.
        r.write(
            "leaf/tests/conflict.fixture",
            &BLOCK.lines().map(|l| format!("    {l}\n")).collect::<String>(),
        );
        r.write("leaf/examples.md", "<<<<<<< example\n=======\n");
        r.write("leaf/closing.md", ">>>>>>> example\n");
        r.write(
            "leaf/lookalikes.txt",
            "<<<<<<<< current\n========\n>>>>>>>> incoming\n<<<<<<<\n>>>>>>>\n",
        );
    });
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn binary_conflict_bytes_are_skipped() {
    let repo = Repo::new();
    let found = markers(&repo, |r| r.write("leaf/binary", &format!("\0{BLOCK}")));
    assert!(found.is_empty(), "{found:?}");
}

#[cfg(unix)]
#[test]
#[ignore = "processor comparison; run alone with --test-threads=1"]
fn added_marker_processor_cost() {
    // timeval uses a 32-bit microsecond field on macOS and a 64-bit field on Linux.
    #[allow(clippy::useless_conversion)]
    fn cpu_us() -> i64 {
        [libc::RUSAGE_SELF, libc::RUSAGE_CHILDREN]
            .into_iter()
            .map(|who| {
                let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
                assert_eq!(unsafe { libc::getrusage(who, usage.as_mut_ptr()) }, 0);
                let usage = unsafe { usage.assume_init() };
                [usage.ru_utime, usage.ru_stime]
                    .into_iter()
                    .map(|t| t.tv_sec * 1_000_000 + i64::from(t.tv_usec))
                    .sum::<i64>()
            })
            .sum()
    }
    for count in [6, 50] {
        let repo = Repo::new();
        repo.write(
            "rust-toolchain.toml",
            &format!("[toolchain]\nchannel = {:?}\n", super::format::channel()),
        );
        repo.commit();
        let base = super::format::git(&repo, &["rev-parse", "HEAD"]);
        repo.write("leaf/src/cost.rs", "pub fn added() {\n    let _ = 1;\n}\n");
        for i in 1..count {
            repo.write(&format!("leaf/cost-{i}.md"), &"ordinary added text\n".repeat(100));
        }
        repo.commit();
        let tree = super::format::git(&repo, &["rev-parse", "HEAD^{tree}"]);
        let root = repo.directory.path().canonicalize().unwrap();
        let units = Units::load(&root, None).unwrap();
        let inputs = inputs::inventory(&root, None).unwrap();
        let run = || {
            crate::checks::format::refusals(
                &root,
                (&base, &tree),
                &units,
                &inputs,
                None,
                &crate::work::Work::default(),
                &[],
            )
            .unwrap()
        };
        assert!(run().is_empty());
        let mut readings = Vec::new();
        for _ in 0..5 {
            let start = cpu_us();
            for _ in 0..20 {
                assert!(run().is_empty());
            }
            readings.push((cpu_us() - start) as f64 / 20_000.0);
        }
        println!("cost files={count} cpu_ms_per_call={readings:?}");
    }
}
