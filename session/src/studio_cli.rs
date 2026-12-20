//! The board's operation rows use its API's serde form without another protocol.
use super::*;
use exact_studio::api::{Bounds, Input, Op as BoardOp};

pub fn studio(request: &Request) -> Outcome {
    let connected = app(request).and_then(|app| {
        if request.verb == "studio declare" {
            start(&app, None)
        } else {
            attach(&app)
        }
    });
    acted(request, connected, |client| {
        let r = request;
        let op = match r.verb {
            "studio declare" => {
                let path = r.cwd.join(target(r));
                let bytes = std::fs::read(&path).map_err(|e| internal(&e.to_string()))?;
                BoardOp::Declare(
                    serde_json::from_slice(&bytes).map_err(|e| internal(&e.to_string()))?,
                )
            }
            "studio select" => BoardOp::Select(target(r).into()),
            "studio deselect" => BoardOp::Deselect(target(r).into()),
            "studio edit" => BoardOp::Edit {
                token: target(r).into(),
                value: r.string("value").unwrap_or_default().into(),
            },
            "studio input" => {
                let input = match r.string("input") {
                    Some("press") if r.string("id").is_some() && r.string("text").is_none() => {
                        Input::Press(r.string("id").unwrap().into())
                    }
                    Some("back") if r.string("id").is_none() && r.string("text").is_none() => {
                        Input::Back
                    }
                    Some("type") if r.string("id").is_some() && r.string("text").is_some() => {
                        Input::Type {
                            test_id: r.string("id").unwrap_or_default().into(),
                            text: r.string("text").unwrap_or_default().into(),
                        }
                    }
                    _ => {
                        return Err(explained(
                            ids::SESSION_CONFLICTING_ARGUMENTS,
                            "use press <id>, type <id> --text <text>, or back",
                        ))
                    }
                };
                BoardOp::Input {
                    scenario: target(r).into(),
                    input,
                }
            }
            "studio tick" => BoardOp::Tick {
                wait_ms: r.integer("wait").unwrap_or_default() as u64,
            },
            "studio show" => BoardOp::Read,
            _ => unreachable!("only declared board rows dispatch here"),
        };
        let bounds = (r.verb == "studio declare"
            && (r.integer("live").is_some() || r.integer("refreshes").is_some()))
        .then(|| Bounds {
            live: r.integer("live").unwrap_or(Bounds::DECLARED.live as i64) as usize,
            refreshes: r
                .integer("refreshes")
                .unwrap_or(Bounds::DECLARED.refreshes as i64) as usize,
        });
        let said = ask(
            client,
            Op::Studio { op, bounds },
            pick!(Answer::Studio,s => s),
        )?;
        match said {
            Ok(said) => Ok(Outcome::new(
                json!({"checkpoint":client.checkpoint(),"said":said}),
                format!(
                    "{}\n",
                    serde_json::to_string_pretty(&said).map_err(|e| internal(&e.to_string()))?
                ),
            )),
            Err(r) => {
                let id = match r.code {
                    exact_studio::api::Code::Unknown => ids::STUDIO_UNKNOWN,
                    exact_studio::api::Code::Declared => ids::STUDIO_DECLARED,
                    exact_studio::api::Code::NoHost => ids::STUDIO_NO_HOST,
                    exact_studio::api::Code::LiveBound => ids::STUDIO_LIVE_BOUND,
                    exact_studio::api::Code::NotReproduced => ids::STUDIO_NOT_REPRODUCED,
                    exact_studio::api::Code::Edit => ids::STUDIO_EDIT,
                };
                let fix = Fix::command(r.fix, Applicability::None, ["exact", "help", request.verb]);
                Err(record(id, r.message, fix))
            }
        }
    })
}

pub fn checkpoint(request: &Request) -> Outcome {
    run(request, |_, client| {
        ask(client, Op::Url, pick!(Answer::Url,u => u))?;
        let checkpoint = client.checkpoint();
        Ok(Outcome::new(
            json!({"checkpoint":checkpoint}),
            format!("{checkpoint}\n"),
        ))
    })
}
