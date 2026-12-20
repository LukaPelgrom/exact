//! Sample every early control before delivering the ordered replay.
use super::{compact_parts, facts, pick, Hooks};

impl Hooks {
    pub(super) fn ordered_adoption(&self) -> Result<String, String> {
        let hold_events =
            "n.addEventListener('keyup',e=>{if(!e.isComposing)controlRelease(n);});n.addEventListener('blur',()=>{if(!document.hidden)controlRelease(n);});";
        let discrete = pick(
            self.other_rows,
            "if(n._control!==2){queue(()=>controlPublish(n,n.model,shape));return}",
        );
        let bound = pick(self.unbound_text, "if(value!==undefined)");
        let writable = pick(self.editable, "if(!cold&&!n.readOnly)return;");
        let all_read = self.all_read();
        let closed = self.closed();
        let sampled = [(closed.is_some(), "!disabled"), (!all_read, "reader")];
        let sampled = facts::tested(&sampled, "&&", "");
        let input = if self.input {
            format!("if(input){{const out=controlSend(n,'input',p,input);if(out!=='CommitRefused'&&n._hold===p&&{}){{n._hold=false;controlRepair(n);}}}}",self.accepted_input())
        } else {
            String::new()
        };
        let change = pick(
            self.change,
            "if(change&&!held)controlSend(n,'change',p,change);",
        );
        let capture = format!(
            "{}{}",
            pick(self.input, "const input=n._input;"),
            pick(self.change, "const change=n._change;")
        );
        let offer = pick(
            self.change_only_text,
            "if(held&&!n._input&&n._change){p.edit=n._edit=(n._edit||0)+1;controlOffer(n,p);}",
        );
        compact_parts(
            include_str!("adopt.js"),
            &[
                ("list", self.local_queue().0),
                ("queue", self.stage()),
                ("drain", self.local_queue().1),
                ("discrete", discrete),
                ("capture", &capture),
                (
                    "disabled",
                    &closed.map_or_else(String::new, |closed| {
                        format!("disabled=n.matches('{closed}'),")
                    }),
                ),
                ("or-disabled", pick(closed.is_some(), "||disabled")),
                (
                    "samples",
                    &if self.presses {
                        format!("{sampled}readers.set(n,{{p,run:deliver}});")
                    } else {
                        String::new()
                    },
                ),
                ("remember", self.remember_restoration()),
                ("reader", pick(!all_read, ",reader=n._input||n._change")),
                ("held-reader", pick(!all_read, "reader&&")),
                ("unread", pick(!all_read, "||!reader")),
                ("bound", bound),
                ("writable", writable),
                ("release", hold_events),
                ("input", &input),
                ("change", change),
                ("offer", offer),
            ],
        )
    }
}
