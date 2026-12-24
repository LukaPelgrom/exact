//! Native adoption on pages with interfering control bindings.
use super::{pick, Hooks};
use crate::control_emission::{optional, when};

// Firefox can restore fields during parsing without an input event. Capture
// edits before the first field and release the listener at activation.
pub(super) const RELOAD_EDITS: &str = "<script>{const s=document.currentScript,r=s.parentNode;\
    if(performance.getEntriesByType('navigation')[0]?.type==='reload'){\
      const edits=new WeakSet(),mark=e=>edits.add(e.target);\
      r.addEventListener('input',mark,true);\
      r._draftEdits=()=>{r.removeEventListener('input',mark,true);delete r._draftEdits;return edits};\
    }s.replaceWith('')}</script>";

impl Hooks {
    pub(crate) fn ordinary_inputs_only(&self) -> bool {
        self.ordinary && self.text_reader_only() && self.all_read()
    }

    pub(super) fn ordinary_adoption(&self) -> String {
        let (focused, queued, fields, guard) = if self.ordinary_inputs_only() {
            ("last=[n,p];", "[n,p]", "[n,p]", "")
        } else {
            (
                "if(n._input)last=[n,true,false,p];",
                "[n,!!n._input,!!n._change,p]",
                "[n,in_,ch,p]",
                pick(self.input, "if(in_)"),
            )
        };
        let run_input = pick(
            self.input,
            "controlRun(n,{type:'input',_early:true,stopPropagation(){}},n._input,p);",
        );
        let run_change = pick(
            self.change,
            "if(ch)controlRun(n,{type:'change',_early:true,stopPropagation(){}},n._change,p);",
        );
        let hold_offer = pick(
            self.text && self.change,
            "else if(n._change){n._edit=(n._edit||0)+1;p.edit=n._edit;controlOffer(n,p);}",
        );
        let opening_edit = if self.change {
            "(r._ed.type==='input'||r._ed.type==='change'&&n._change)"
        } else {
            "r._ed.type==='input'"
        };
        let bound_val = pick(self.unbound_text, "value!==undefined&&");
        let persisted = when(self.persisted_text);
        let reload = persisted(if self.atoms {
            "const upgrades=r._draftEdits?.upgrades,edited=r._draftEdits?.();\
             if(upgrades)for(const [field,n]of upgrades)if(edited.has(field))edited.add(n);"
        } else {
            "const edited=r._draftEdits?.();"
        });
        let restored = persisted("edited&&n.hasAttribute('data-exact-persist')?!edited.has(n):");
        let discrete = pick(
            self.checked || self.range || self.calendar || self.select,
            "if(n._control!==2){controlPublish(n,value,shape);continue;}",
        );
        let unread = optional(self.unread_row, || {
            format!("if(!n._input&&!n._change){{if({bound_val}cur!==value)controlRepair(n,true);continue;}}")
        });
        let editable_guard = pick(
            self.editable,
            "if(!n._input&&!n._change&&!n.readOnly)continue;",
        );
        // Activation holds at most the focused field it queued, and nothing holds a field
        // later, so only that field listens for the key or blur that releases it.
        format!(
            "let controlEarly=[];\
             function controlActivate(){{\
               {reload}\
               const items=controlEarly;controlEarly=null;if(!items?.length)return;\
               const active=document.activeElement,reads=items.map(([n,v,s])=>[n,v,s,controlRead(n)]),deliveries=[];let last;\
               for(const [n,value,shape,p]of reads){{\
                 {discrete}\
                 n.model=value;const cur=p.value,cold=n.defaultValue;\
                 if({restored}cur===cold){{if({bound_val}cur!==value)controlRepair(n,true);continue;}}\
                 {editable_guard}\
                 {unread}\
                 const seen=cur===value||r._ed?.target===n&&{opening_edit};\
                 if(n===active){{n._hold=true;n.addEventListener('keyup',e=>{{if(!e.isComposing)controlRelease(n);}});n.addEventListener('blur',()=>controlRelease(n));if(!seen){{{focused}{hold_offer}}}continue;}}\
                 if(seen)continue;\
                 deliveries.push({queued});\
               }}\
               if(last)deliveries.push(last);\
               for(const {fields}of deliveries){{{guard}{run_input}{run_change}}}\
             }}"
        )
    }
}
