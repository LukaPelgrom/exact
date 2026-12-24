use super::*;
use crate::edit::SelectedSite;

impl Held {
    /// Check the authored edit before offering it to the carrier.
    /// The source is written once the host has taken it, and only if both accept.
    /// A host that states it refuses the verb is not asked.
    pub(super) fn styled(
        &mut self,
        app: Option<&Path>,
        record: Record,
        permit: Option<&crate::paint_requests::Permit>,
        selected: Option<SelectedSite>,
        expect: Option<&str>,
    ) -> Result<Said, Refused> {
        self.require_replay("set-style", Code::EditRefused)?;
        let (
            Record::SetStyle {
                test_id,
                property,
                value,
            },
            None,
        ) = (&record, self.refuses(&record))
        else {
            return host_said(self.send(record));
        };
        let no_app = "the session acts for no app directory, so it holds no source to edit";
        let dir = app
            .and_then(Path::parent)
            .ok_or(Refused::new(Code::Malformed, no_app))?;
        let refused = |r: crate::edit::Refusal| edit_refused(self.at, r.diagnostic());
        let compile = |message| refused(crate::edit::Refusal::Compile(message));
        let in_place = matches!(self.host, Launched::InPlace(_));
        let target = crate::edit::StyleTarget::new(test_id, selected.as_ref(), expect);
        let edit = if in_place {
            crate::edit::locate_in(dir, target, property, value, &[])
        } else {
            crate::edit::check_target(dir, target, property, value, None)
        };
        let edit = match edit {
            Ok(edit) => edit,
            Err(r) => return refused(r),
        };
        let place = edit.place();
        let sent = if in_place || selected.is_some() {
            Sent::Styled(
                record.clone(),
                place.file.clone(),
                selected.as_ref().map(|site| site.place.clone()),
            )
        } else {
            Sent::Record(record.clone())
        };
        let malformed = |e: String| Refused::new(Code::Malformed, e);
        let prior = self.journal.len();
        let taken = if let Launched::InPlace(carrier) = &mut self.host {
            // The candidate and the live carrier must describe the same checked inputs.
            if exact_session_host::revision(dir).map_err(malformed)? != carrier.about().design {
                return compile(
                    "the app changed since the page was published; reopen it before editing".into(),
                );
            }
            if permit.is_some_and(crate::paint_requests::Permit::superseded) {
                return host_said(exact_session_host::superseded_edit(self.at, "set-style"));
            }
            let compiled = match crate::edit::mapped(&edit) {
                Ok(compiled) => compiled,
                Err(error) => {
                    let range = edit.compile_range(&error);
                    let mut diagnostic =
                        crate::edit::compile_refusal(error, dir, None).diagnostic();
                    diagnostic.range = range.or(diagnostic.range);
                    return edit_refused(self.at, diagnostic);
                }
            };
            let staged = match crate::edit::stage_text_for(
                &edit.path,
                &edit.before,
                &edit.after,
                carrier.edit_holder().clone(),
            ) {
                Ok(staged) => staged,
                Err(error) => return compile(error.into()),
            };
            let claim = || permit.is_none_or(crate::paint_requests::Permit::publish);
            let checked = CheckedStyle {
                before: &edit.before,
                after: &edit.after,
                compiled: &compiled,
                range: [place.start as u32, place.end as u32],
                claim: &claim,
                selected: selected.is_some(),
            };
            let mut taken = carrier.send_style(record.clone(), checked);
            if matches!(taken.result, Ok(Answered::StyleSet(_))) {
                let splice = SavedSplice::style(&edit, &place);
                if let Err(refusal) =
                    self.commit_offer(staged, sent, &mut taken, UndoEdit::Splice(splice))
                {
                    self.shift_selection(prior, &edit.before, &edit.after, &place);
                    return Err(refusal.into());
                }
            }
            taken
        } else if selected.is_some() || self.host.staged().is_some() {
            let digest = exact_session_host::revision_of(&[], edit.before.as_bytes());
            let commit = Box::new(|| crate::edit::commit(&edit));
            let accepted = match selected {
                Some(site) => {
                    match self.host.staged_at() {
                        Some(carrier) => {
                            carrier.staged_style_at(record, &site.place, &digest, commit)
                        }
                        None => {
                            let name = &self.host.about().host;
                            let diagnostic = Diagnostic::new(
                                ids::CLI_HOST_UNSUPPORTED,
                                format!("`{name}` cannot stage a style edit by selection; give a test id"),
                            ).fix(Fix::command("Read the typed edit usage", Applicability::None, ["exact", "help", "set-style"]));
                            return edit_refused(self.at, diagnostic);
                        }
                    }
                }
                None => self
                    .host
                    .staged()
                    .expect("the staged carrier")
                    .staged_style(record, &digest, commit),
            };
            let result = match accepted {
                Ok(accepted) => {
                    self.at = accepted.at;
                    self.remember(&accepted.work);
                    self.publish(sent, Reached(accepted.url, accepted.work));
                    Ok(Answered::StyleSet(accepted.applied))
                }
                Err((at, diagnostic)) => {
                    self.at = at;
                    Err(diagnostic)
                }
            };
            Answer {
                at: self.at,
                result,
            }
        } else {
            self.ensure_replayable(prior).map_err(|why| {
                Refused::new(
                    Code::EditRefused,
                    format!(
                        "the style edit requires rollback through the accepted checkpoint: {why}"
                    ),
                )
            })?;
            // Staged before the host is asked: a source that cannot be written refuses
            // with nothing sent.
            let staged = match crate::edit::stage(&edit) {
                Ok(staged) => staged,
                Err(error) => return compile(error),
            };
            let taken = self.host.send(record.clone());
            if matches!(taken.result, Ok(Answered::StyleSet(_))) {
                let accepted = Self::observe(&mut self.host).and_then(|observation| {
                    staged.commit().map_err(String::from)?;
                    Ok(observation)
                });
                let (at, mut reached) = match accepted {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        let restore = self.reopen_by_records(self.journal.len());
                        let refusal = Refused::new(
                            Code::EditRefused,
                            match &restore {
                                Ok(_) => error,
                                Err(why) => {
                                    format!("{error}; reopen the accepted checkpoint: {why}")
                                }
                            },
                        );
                        if restore.is_err() {
                            self.unrestored = Some(refusal.clone());
                        }
                        return Err(refusal);
                    }
                };
                self.at = at;
                self.remember(&reached.1);
                self.aliases.publish(&mut reached.1);
                self.publish(sent, reached);
            }
            taken
        };
        match &taken.result {
            Ok(Answered::StyleSet(_)) => {}
            Err(_) => return host_said(taken),
            Ok(other) => return edit_refused(self.at, protocol_refusal("set-style", other)),
        }
        self.shift_selection(prior, &edit.before, &edit.after, &place);
        self.edited(taken, edit.diff, None, Some(place), None)
    }

    pub(super) fn shift_selection(
        &mut self,
        prior: usize,
        before: &str,
        after: &str,
        place: &api::EditPlace,
    ) {
        if prior == self.journal.len() {
            return;
        }
        // Each recorded place moves only when it is in the edited file, a caller's included.
        if let Some((_, Some(identity))) = self.selection.last() {
            let shift = crate::authored::Shift::new(
                &place.file,
                before,
                after,
                [place.start as u32, place.end as u32],
            );
            let mut next = identity.clone();
            let next = shift.apply(&mut next).ok().map(|()| next);
            if next.as_ref() != Some(identity) {
                self.selection.push((self.journal.len(), next));
            }
        }
    }
}

impl Running {
    pub(crate) fn edit_style(
        &mut self,
        name: &str,
        test_id: Option<String>,
        property: String,
        value: exact_session_host::StyleChange,
        expect: Option<&str>,
        permit: Option<&crate::paint_requests::Permit>,
    ) -> Result<Said, Refused> {
        if let Some(held) = self.held.get(name) {
            held.available()?;
        }
        let app = self.app.clone();
        let (test_id, selected) = match test_id {
            Some(test_id) => (test_id, None),
            None => match self.style_selection(name, app.as_deref()) {
                Ok((label, place)) => (label, Some(place)),
                Err(diagnostic) => {
                    let at = self
                        .held
                        .get(name)
                        .map_or_else(Revisions::default, |held| held.at);
                    return edit_refused(at, diagnostic);
                }
            },
        };
        self.sent += 1;
        let record = Record::SetStyle {
            test_id,
            property,
            value,
        };
        self.get(name)?
            .styled(app.as_deref(), record, permit, selected, expect)
    }

    fn style_selection(
        &mut self,
        name: &str,
        app: Option<&Path>,
    ) -> Result<(String, SelectedSite), Diagnostic> {
        use crate::edit::{held, no_selection, selected_site};
        use exact_session_host::selection::Candidate;
        let host = self
            .held
            .get_mut(name)
            .ok_or_else(|| no_selection("No node is selected"))?;
        if host
            .host
            .about()
            .refuses
            .iter()
            .any(|verb| verb == "select")
        {
            return Err(host.host.about().refusal("select"));
        }
        let identity = host
            .selection
            .last()
            .and_then(|(_, identity)| identity.as_ref())
            .ok_or_else(|| no_selection("No node is selected"))?;
        let read = host
            .host
            .send(Record::SelectNode(Candidate::Site(identity.clone())));
        let current = match read.result {
            Ok(Answered::SelectionRead(found)) => {
                Selection::from_read(found, read.at.presented).map_err(protocol_error)?
            }
            Ok(Answered::SelectionStale(stale)) => Selection::Stale(stale),
            Ok(other) => return Err(protocol_refusal("select", &other)),
            Err(diagnostic) => return Err(*diagnostic),
        };
        let selected = held(current).map_err(no_selection)?;
        let expected = selected.presented_node().map_err(protocol_error)?;
        let app = app.and_then(Path::parent).ok_or_else(|| {
            crate::edit::Refusal::Compile("The session holds no app".into()).diagnostic()
        })?;
        let record = Record::Selected {
            expected,
            property: None,
        };
        if let Some(verb) = host.refuses(&record) {
            return Err(host.host.about().refusal(verb));
        }
        let (file, site) = match host.host.send(record).result {
            Ok(Answered::Inspected { file, site }) => (file, site),
            Err(diagnostic) => return Err(*diagnostic),
            Ok(other) => return Err(protocol_refusal("inspect", &other)),
        };
        selected_site(app, selected, file, &site, Some(identity))
    }
}

pub(super) fn protocol_refusal(verb: &str, answer: &Answered) -> Diagnostic {
    protocol_error(format!("The host answered `{verb}` with {answer:?}"))
}

fn protocol_error(message: String) -> Diagnostic {
    Diagnostic::new(ids::SESSION_REFUSED, message).fix(Fix::command(
        "Reopen the host with a matching carrier",
        Applicability::None,
        ["exact", "help", "open"],
    ))
}

pub(super) fn edit_refused(at: Revisions, diagnostic: Diagnostic) -> Result<Said, Refused> {
    host_said(Answer {
        at,
        result: Err(Box::new(diagnostic)),
    })
}

#[cfg(test)]
#[path = "style_tests.rs"]
mod tests;
