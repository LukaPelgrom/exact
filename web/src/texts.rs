//! Localized texts on the web (LLP 1060). The locale slot changes only once
//! the selected table is available.
use crate::{plan::Plan, resource::quote};
use exact_plan::LocalesRow;
use std::collections::BTreeMap;

const DIR: &str = "exact-texts";

// The compiler bakes only keys used by runtime calls. A clock alone can
// select locale names without contributing any messages.
pub(crate) fn enabled(plan: &Plan) -> bool {
    !plan.texts.is_empty()
}

/// Whether the page can need the table of a language other than its base.
pub(crate) fn loads(plan: &Plan) -> bool {
    plan.locales.len() > 1 && slot(plan).is_some()
}

fn slot(plan: &Plan) -> Option<usize> {
    let locale = plan.locale.filter(|_| enabled(plan))?;
    crate::resource::slots(plan)
        .iter()
        .position(|&id| id == locale.0)
}

pub(crate) fn clock_slot(plan: &Plan) -> Option<usize> {
    slot(plan).filter(|_| crate::wall_time::reads(plan).contains("resolvedLocale"))
}

/// The longest matching subtag prefix, as in Plan::resolve_locale.
pub(crate) fn lookup(plan: &Plan) -> String {
    let tags = crate::resource::comma(plan.locales.iter().map(|row| quote(plan.str(row.name))));
    format!("const tags=[{tags}];let requested=navigator.language.toLowerCase(),resolved;while(requested){{resolved=tags.find(tag=>tag.toLowerCase()===requested);if(resolved)break;const end=requested.lastIndexOf('-');if(end<0)break;requested=requested.slice(0,end);}}")
}

fn table(plan: &Plan, row: &LocalesRow) -> String {
    let texts = &plan.texts[row.texts.start as usize..][..row.texts.len as usize];
    let table: BTreeMap<_, _> = texts
        .iter()
        .map(|t| (plan.str(t.key), plan.str(t.text)))
        .collect();
    serde_json::to_string(&table).unwrap()
}

pub(crate) fn assets(plan: &Plan, assets: &mut BTreeMap<String, Vec<u8>>) {
    if !enabled(plan) {
        return;
    }
    for row in plan.locales.iter().skip(1) {
        let name = format!("{DIR}/{}.json", plan.str(row.name));
        assets.insert(name, table(plan, row).into_bytes());
    }
}

pub(crate) fn runtime(plan: &Plan) -> String {
    let Some(slot) = slot(plan) else {
        return String::new();
    };
    let base = &plan.locales[0];
    // JSON.parse preserves every catalog key, including "__proto__".
    let mut js = format!(
        "const $baseTexts=JSON.parse({}),$texts={{[{}]:$baseTexts}};",
        quote(&table(plan, base)),
        quote(plan.str(base.name)),
    );
    js.push_str("function $t(l,k,a){const t=$texts[l],s=Object.hasOwn(t,k)?t[k]:$baseTexts[k];");
    if plan.texts.iter().any(|row| {
        exact_plan::strings::placeholders(plan.str(row.text))
            .next()
            .is_some()
    }) {
        crate::expr::Helper::CheckedJoin.require(plan);
        // Validation leaves only escaped literals and named variables. Bound
        // repeated substitutions before allocating the expanded message.
        js.push_str(concat!(
            r"if(a.length){const parts=s.split(/(\\.|{[^}]+})/g),args=Object.create(null);",
            "for(let i=0;i<a.length;i+=2)args[a[i]]=a[i+1];",
            r"for(let i=1;i<parts.length;i+=2){const p=parts[i];parts[i]=p[0]==='\\'?p[1]:args[p.match(/[\w-]+/)[0]]??p;}",
        ));
        js.push_str(&format!(
            "return $checkedJoin(parts,'',{});}}",
            exact_plan::strings::MAX_STRING
        ));
    }
    js.push_str(r"return s.replace(/\\(.)/g,'$1');}");
    let clock = clock_slot(plan).is_some();
    if clock {
        js.push_str(&format!("let $textsReady={};", quote(plan.str(base.name))));
    }
    if plan.locales.len() == 1 {
        return js;
    }
    let (current, apply) = if clock {
        (
            "$textsReady".to_owned(),
            "$textsReady=l;platformSample(true);".to_owned(),
        )
    } else {
        (format!("s{slot}"), format!("turn(()=>write({slot},l));"))
    };
    js.push_str(&format!(
        concat!(
            "const $loading=new Set();let $wanted;",
            "async function $textsSelect(){{if(hidden||!r.isConnected)return;",
            "{lookup}const l=$wanted=resolved??tags[0];",
            "if(!$texts[l]){{if($loading.has(l))return;$loading.add(l);",
            "try{{const response=await fetch('/{dir}/'+l+'.json');",
            "if(!response.ok)throw Error('HTTP '+response.status);$texts[l]=await response.json();}}",
            "catch(e){{console.error('Exact texts for '+l+' did not load',e);return;}}",
            "finally{{$loading.delete(l);}}}}",
            "if($wanted===l&&!hidden&&r.isConnected&&{current}!==l){{{apply}}}}}",
            "queueMicrotask($textsSelect);addEventListener('languagechange',$textsSelect);",
            "r.addEventListener('exact-retire',()=>removeEventListener('languagechange',$textsSelect),{{once:true}});"
        ),
        lookup=lookup(plan), dir=DIR, current=current, apply=apply
    ));
    js
}

#[cfg(test)]
#[path = "texts_tests.rs"]
mod tests;
