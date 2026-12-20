use super::*;
use crate::api::Reply;

fn offer(target: &str, property: Option<&str>, value: &str) -> Op {
    let record = match property {
        Some(property) => {
            serde_json::json!({"set_style":{"test_id":target,"property":property,"value":value}})
        }
        None => serde_json::json!({"set_token":{"name":target,"value":value}}),
    };
    Op::Host {
        host: "web".into(),
        record,
    }
}

#[derive(Clone, Copy)]
enum Seed {
    None,
    Barrier,
    ReadEveryOffer,
}

struct Design(PathBuf);
impl Drop for Design {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn check(
    seed: Seed,
    property: Option<&str>,
    value: &str,
    names: [&str; 2],
) -> Result<(), &'static str> {
    for count in [8, 64, 512] {
        let dir = std::env::temp_dir().join(format!(
            "exact-scrub-{}-{}-{count}",
            std::process::id(),
            std::thread::current().name().unwrap()
        ));
        std::fs::create_dir(&dir).unwrap();
        let app = Design(dir);
        let mut design = "forma scrub\n\ndials\n  roundness: length = inherit\n\ntheme\n  one = #223344\n  two = #334455\n  -exact-secondary-label = #445566 scheme=fixed\n  control.radius = roundness\n".to_owned();
        for i in 0..count {
            design.push_str(&format!("  retained.token{i} = #111111\n"));
        }
        std::fs::write(app.0.join("app.forma"), design).unwrap();
        let start = std::time::Instant::now();
        let queue = Ingress::new(Some(&app.0));
        let (actor, received) = std::sync::mpsc::channel();
        let (reply, _) = std::sync::mpsc::channel::<Reply>();
        let send = |target, property| {
            match seed {
                Seed::None => {}
                Seed::Barrier => queue.barrier(),
                Seed::ReadEveryOffer => queue.queue.lock().unwrap().design = None,
            }
            let op = offer(target, property, value);
            assert!(queue
                .send(&actor, Msg::Call(1, Ok(op), reply.clone()))
                .is_ok());
            match received.recv().unwrap() {
                Msg::Edit(_, _, _, _, permit) => permit,
                _ => panic!("valid edit enters the queue"),
            }
        };
        let first = send(names[0], property);
        assert!(first.publish());
        let queued: Vec<_> = (0..count)
            .map(|i| send(names[i % names.len()], property))
            .collect();
        let last = queued.last().unwrap();
        let preparing = queued.iter().filter(|permit| !permit.superseded()).count();
        if preparing != 1 {
            return Err("more than one queued value was admitted to compilation");
        }
        let (reads, resolutions, supersessions) = {
            let queue = queue.queue.lock().unwrap();
            (queue.reads, queue.resolutions, queue.supersessions)
        };
        if reads > usize::from(property.is_none()) {
            return Err("more than one design snapshot was read");
        }
        assert_eq!(reads, usize::from(property.is_none()));
        assert_eq!(resolutions, usize::from(property.is_none()) * (count + 1));
        assert_eq!(supersessions, count);
        assert!(!queued[0].publish());
        assert!(last.publish());
        assert!(!first.superseded());
        eprintln!(
            "{property:?} {value}: {count} queued, {preparing} eligible, {reads} design reads, {resolutions} resolutions, {supersessions} supersession attempts, 2 publication claims, {} µs",
            start.elapsed().as_micros(),
        );
        let before_read = send(names[0], property);
        assert!(queue
            .send(&actor, Msg::Call(2, Ok(Op::Url), reply.clone()))
            .is_ok());
        assert!(matches!(received.recv().unwrap(), Msg::Call(..)));
        let after_read = send(names[0], property);
        let different_target = send("two", property);
        assert!(
            !before_read.superseded() && !after_read.superseded() && !different_target.superseded()
        );
    }
    Ok(())
}

#[test]
fn seeded_edit_queue_keeps_only_latest_between_barriers() {
    for (property, value) in [
        (Some("opacity"), "0.2"),
        (Some("font-size"), "20px"),
        (Some("color"), "#245f93"),
        (Some("box-shadow"), "0 2px 4px #555555"),
        (None, "light-dark(#245f93, #8ec8fa)"),
        (None, "12px"),
    ] {
        assert_eq!(check(Seed::None, property, value, ["one"; 2]), Ok(()));
        assert_eq!(
            check(Seed::Barrier, property, value, ["one"; 2]),
            Err("more than one queued value was admitted to compilation")
        );
    }
}
#[test]
fn seeded_token_spellings_coalesce_by_declaration() {
    for (value, spellings) in [
        ("#335577", ["secondary-label", "-exact-secondary-label"]),
        ("12px", ["roundness", "dial:roundness"]),
    ] {
        assert_eq!(check(Seed::None, None, value, spellings), Ok(()));
        assert_eq!(
            check(Seed::Barrier, None, value, spellings),
            Err("more than one queued value was admitted to compilation")
        );
        assert_eq!(
            check(Seed::ReadEveryOffer, None, value, spellings),
            Err("more than one design snapshot was read")
        );
    }
}
