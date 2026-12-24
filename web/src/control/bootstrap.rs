//! The script that adopts the controls of a published page, and the change listener it shares with the row writer.
use super::*;

impl Hooks {
    #[rustfmt::skip]
    pub(crate) fn bootstrap(&self, startup: bool, choices: bool) -> Result<String, String> {
        if !self.ordinary {
            admission::writer();
        }
        let gestures = !self.ordinary && self.routed && (self.presses || choices);
        if self.input_text() && !startup && !gestures {
            return Ok(self.text_history());
        }
        let unread = pick(self.unread, "const controlObserve=e=>{const n=e.target;if(n._control===1&&!n._reader)controlRepair(n)};r.addEventListener('input',controlObserve,true);");
        let restore = self.input || self.change;
        let select = pick(self.select, if self.ordinary {
            "n.localName==='select'?n.options[n._choices?.get(n.model)??0]?.value:"
        } else {
            "n.localName==='select'?(n._choices?n.options[n._choices.get(n.model)??0]?.value:n.model):"
        });
        let range = pick(self.range, "n._painted??");
        let bound = pick(self.unbound_text, "if(n._control===2&&n.model===undefined)continue;");
        let early = startup && restore;
        let observation = if early && self.ordinary {
            "const p=snapshots?snapshots.get(n):controlRead(n);if(!p)continue;"
        } else if early {
            "const p=snapshots?snapshots.get(n):controlRead(n);if(!p||snapshots&&n._control===2)continue;"
        } else {
            "const p=controlRead(n);"
        };
        let replay = !self.ordinary && self.activates_early();
        let held = pick(replay, "&&(!n._hold||p.value!==n._hold.value)");
        let consumed = pick(replay && self.routed, CONSUMED_RESTORATION);
        let declined = pick(gestures && self.presses, "if(n._declined){if(n._declined[0]===p.value&&n._declined[1]===n.model)continue;delete n._declined;}");
        let offered = pick(gestures && self.change, "if(n._offer&&(p.checked??p.value)===(n._offer.checked??n._offer.value))continue;");
        let all_read = self.all_read();
        let [order, queue, last] = self.return_order();
        let shown = if self.checked { "(p.checked??p.value)" } else { "p.value" };
        let read = format!("{bound}{observation}{declined}{consumed}{offered}if({shown}!==({select}{range}n.model){held}){queue}");
        let read = if !restore {
            String::new()
        } else if all_read {
            read
        } else {
            format!("if(n._input||n._change){{{read}continue;}}")
        };
        let deliver = optional(restore, || {
            let send = replay && !self.input_text();
            let input = if send {
                pick(self.input, "if(n._input)controlSend(n,'input',p);")
            } else if self.ordinary_inputs_only() {
                pick(self.input, "controlRun(n,{type:'input',stopPropagation(){}},n._input,p);")
            } else { pick(
                self.input,
                "if(n._input)controlRun(n,{type:'input',stopPropagation(){}},n._input,p);",
            ) };
            let change = if send {pick(self.change, "if(n._change)controlSend(n,'change',p);")} else {pick(
                self.change,
                "if(n._change)controlRun(n,{type:'change',stopPropagation(){}},n._change,p);",
            ) };
            let observed = pick(gestures && self.text && self.input, "if(n._control===2)n._observed=e?.type==='input'&&e.target===n?e:p.value;");
            format!("{last}for(const [n,p] of pending){{{observed}{input}{change}}}")
        });
        let targets = if self.textarea { self.textarea_targets() } else { "input,select" };
        let open = if early && self.ordinary {
            "let controlRestored;function controlSnapshot(e){".into()
        } else if early {
            let before = pick(choices, "r._before?.has(n)?null:");
            format!("let controlRestored;function captureControls(){{{}controlRestored=new Map();for(const n of r.querySelectorAll('{targets}'))controlRestored.set(n,{before}controlRead(n));}}function controlSnapshot(e,nodes){{",pick(choices || self.presses,"r._sample?.();"))
        } else if gestures {
            "function controlSnapshot(e,nodes){".into()
        } else {
            "addEventListener('pageshow',e=>{".into()
        };
        let quiet = pick(!self.ordinary && early && (self.checked || self.select), include_str!("quiet-start.js"));
        let open = quiet.lines().map(str::trim).collect::<String>() + &open;
        let click_read = pick(self.click && gestures,
            "if(e?.type==='click'&&n._control===1&&n===e.target.closest?.('[data-control-press]'))continue;");
        // The gesture argument and its reader use the same property sample.
        // Gather all arguments before delivering any field's observation.
        let (argument, read) = if !self.ordinary && self.freeze_gestures {
            let argument = "const slot=n.dataset.gestureSlot;let shown;if(e?._fields&&slot!==undefined){shown=controlRead(n);e._fields.set(+slot,n.type==='range'?Number(shown.value):shown.checked??shown.value);}";
            let argument = if restore { argument } else {
                "const slot=n.dataset.gestureSlot;if(e?._fields&&slot!==undefined)e._fields.set(+slot,n.type==='checkbox'?n.checked:n.type==='range'?n.valueAsNumber:n.value);"
            };
            (argument,read.replace("controlRead(n);", "(shown??controlRead(n));"))
        } else { ("",read) };
        let read = argument.to_owned() + click_read + &read;
        let restored = self.selected.then(|| compact_parts(include_str!("../control-snapshot.js"), &[
            ("snapshot-open", &open),
            ("snapshot-guard", if gestures {
                "if(hidden||e?.persisted||e?.type==='pageshow'&&performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;"
            } else if early {
                "if(hidden||e?.persisted||performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;"
            } else {
                "if(hidden||e.persisted||performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;"
            }),
            ("snapshot-start", &format!("{}{}", pick(early, if self.ordinary {
                "if(adoption){controlRestored=new Map();return;}const snapshots=controlRestored;controlRestored=undefined;"
            } else {
                "if(adoption){captureControls();return;}const snapshots=controlRestored;"
            }),
                pick(restore, order))),
            ("snapshot-close", if early || gestures { "}addEventListener('pageshow',controlSnapshot);" } else { "});" }),
            ("snapshot-read", &read),
            ("snapshot-repair", if restore && all_read { "" } else if gestures { "if(!e||e.type==='pageshow')controlRepair(n);" } else { "controlRepair(n);" }),
            ("snapshot-targets", &format!("{}r.querySelectorAll('{targets}')",pick(gestures,"nodes??"))),
            ("snapshot-deliver", &deliver),
        ])).transpose()?.unwrap_or_default();
        let freeze_work = pick(self.development, "$work.controlFreezeVisits=($work.controlFreezeVisits||0)+1;");
        let shared = pick(self.routed, "r._controlOffers??=");
        let kept = optional(self.change, || format!("const controlOffers={shared}new Set();addEventListener('pagehide',e=>{{if(!hidden&&e.persisted)for(const n of controlOffers){{{freeze_work}controlEnd(n);}}}});"));
        if !gestures {
            return Ok(owned(&format!("{unread}{restored}{kept}")).into_owned());
        }
        let observations = include_str!("observe.js");
        let gesture_events = if self.text || self.editable {
            "['pointerdown','keydown','beforeinput','compositionstart','compositionend','click','submit']"
        } else {
            "['pointerdown','keydown','click','submit']"
        };
        let peers = if self.other_rows && !self.gesture_targets.is_empty() {
            "if(n._control===1){controlSnapshot(e,[...controlFields()].filter(other=>other!==n));return;}".to_owned()
        } else { String::new() };
        let observations = observations.replace("/*control.targets*/", self.textarea_targets())
            .replace("/*control.gesture-events*/", gesture_events)
            .replace("/*control.choice-peers*/", &peers)
            .replace("/*control.fields*/", if self.gesture_targets.is_empty() { "[]" } else { "controlFields()" })
            .replace("/*control.arguments*/",if self.freeze_gestures {
                "if(e.type==='submit'&&enterFields){e._fields=enterFields;enterFields=null;return;}if(e.type==='click'||e.type==='submit')e._fields=new Map();else if(e.type==='keydown'&&e.key==='Enter')enterFields=e._fields=new Map();"
            } else {pick(self.submit,"if(e.type==='submit'&&enterFields)return;if(e.type==='keydown')enterFields=e.key==='Enter';")})
            .replace("/*control.enter*/",pick(self.freeze_gestures || self.submit,"let enterFields;"))
            .replace("/*control.forget-enter*/",pick(self.freeze_gestures || self.submit,"enterFields=null;"));
        let observations = observations.lines().map(str::trim).collect::<String>();
        // The fields a gesture can read are found once and kept as their rows are recorded:
        // an event reads that list and queries nothing.
        let fields = optional(!self.gesture_targets.is_empty(), || format!("r._fields=new Set([{}]);r._fieldNodes=new Set(r.querySelectorAll('{}'));function controlFields(){{for(const n of r._fieldNodes)if(!r.contains(n))r._fieldNodes.delete(n);return r._fieldNodes;}}", self.gesture_keys, self.gesture_targets));
        let observations = fields + &observations;
        let observations = if !self.text && !self.editable && !self.freeze_gestures {
            format!("if(performance.getEntriesByType('navigation')[0]?.type==='back_forward'){{{observations}}}")
        } else {
            observations
        };
        let parsed = pick(!early, "if(performance.getEntriesByType('navigation')[0]?.type==='back_forward'){const parsed=()=>setTimeout(()=>setTimeout(()=>controlSnapshot()));if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',parsed,{once:true});else parsed();}");

        Ok(owned(&format!("{unread}{restored}{observations}{parsed}{kept}")).into_owned())
    }

    // Native blur delivers a pending edit first. Only that field's trusted
    // change may join the turn while it publishes the destination.
    pub(super) fn change_listener(&self) -> &'static str {
        if self.route_blur {
            "n.onchange=e=>{const run=()=>controlRun(n,e,n._change);return e.isTrusted?routeFieldEvent(e,run):run()};"
        } else {
            "n.onchange=e=>controlRun(n,e,n._change);"
        }
    }

    pub(super) fn change_reader(&self) -> String {
        if !self.change {
            return String::new();
        }
        let listener = self.change_listener();
        let blur = pick(
            self.ordinary || self.other_rows,
            "if(n._control===1)n.onblur=()=>{if(n._offer)controlOffer(n,null)};",
        );
        format!("n._change=events?.find(e=>e.event[0]==='change')?.press||(row.event?.[0]==='change'?row.press:null);if(n._change){{{listener}{blur}}}")
    }
}
