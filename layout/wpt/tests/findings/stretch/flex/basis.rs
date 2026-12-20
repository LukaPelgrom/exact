use super::*;
use crate::seeds::HARNESS;

#[test]
fn a_stretch_basis_fits_the_margin_box_before_shrinking() {
    let page = r#"<div id="t" style="display:flex;width:120px">
        <div style="flex:0 1 stretch;min-width:0;margin:0 10px;border:4px solid;padding:6px"
            data-expected-width="52" data-expected-client-width="44"></div>
        <div style="flex:0 1 120px" data-expected-width="48"></div>
    </div>"#;
    for basis in [
        "0 1 stretch",
        "stretch 0 1",
        "stretch 0",
        "0 1 auto;flex-basis:stretch",
    ] {
        admit(&page.replace("0 1 stretch", basis), CHECK);
    }
    let fixed = page.replace("0 1 stretch", "0 0 stretch");
    assert!(matches!(fixture(&fixed, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "100"));
    for invalid in [
        page.replace("display:flex", "display:grid"),
        page.replace("min-width:0", "position:absolute"),
    ] {
        refuse(&invalid, CHECK, "value flex-basis");
    }
}

#[test]
fn a_stretch_basis_uses_the_container_inline_size_for_percentage_margins() {
    admit(
        r#"<div id="t" style="display:flex;width:120px;height:90px">
            <div style="writing-mode:vertical-rl;flex:0 0 stretch;margin-left:10%;margin-right:5%;
                        width:30px;min-width:0;padding:6px;border:2px solid"
                data-expected-width="102" data-expected-client-width="98"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_column_stretch_basis_uses_content_until_the_height_is_definite() {
    let page = r#"<div id="t" style="display:flex;flex-direction:column;width:120px">
        <div style="flex-basis:stretch;height:87px;min-height:0"
            data-expected-height="35"><div style="height:35px"></div></div>
    </div>"#;
    admit(page, CHECK);
    let definite = page.replace("width:120px", "width:120px;height:130px");
    admit(
        &definite,
        r#"<script>document.body.offsetTop; document.getElementById('t').style.height = 'auto';
            checkLayout('#t');</script>"#,
    );
    assert!(matches!(fixture(&definite, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "130"));
}

#[test]
fn a_basis_cannot_separate_the_two_flex_factors() {
    let page = r#"<style>#t {flex:0 0 45px}</style><div style="display:flex;width:120px">
        <div id="t" style="width:30px;flex:2 auto 1!important" data-expected-width="45"></div>
    </div>"#;
    for middle in ["auto", "0%", "25px", "stretch", "max-content"] {
        admit(&page.replace("auto", middle), CHECK);
    }
    for valid in ["auto 2 1", "2 1 auto", "2 1 0", "0% 2 1"] {
        let changed = page.replace("2 auto 1", valid);
        assert!(
            matches!(fixture(&changed, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "120"),
            "{valid}"
        );
    }
    refuse(
        &page.replace("auto", "var(--basis)"),
        CHECK,
        "value flex-shrink",
    );
    refuse(
        page,
        r#"<script>document.getElementById('t').style.flex = '2 auto 1'; checkLayout('#t');</script>"#,
        "value flex-shrink",
    );
    admit(
        r#"<div id="t" style="display:flex;width:120px">
            <div style="flex:25px 2 0" data-expected-width="75"></div>
            <div style="flex:1 0 20px" data-expected-width="45"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn paragraph_labels_do_not_size_sibling_flex_items() {
    let page = r#"<p style="margin-bottom:4px">Row</p>
        <div style="display:flex;width:120px">
          <div class="item" style="flex:0 1 stretch;margin:10%;border:3px solid"
            data-expected-client-width="90"></div>
        </div>
        <p>Column</p>
        <div style="display:flex;width:120px;flex-direction:column">
          <div class="item" style="flex:0 1 stretch;min-height:0" data-expected-client-height="35">
            <div style="height:35px"></div>
          </div>
        </div>"#;
    let check = "<script>checkLayout('.item')</script>";
    admit(page, check);
    for metric in ["data-offset-y", "data-expected-scroll-height"] {
        refuse(
            &page.replace("data-expected-client-height", metric),
            check,
            "font",
        );
    }
    refuse(&format!(r#"<div id="log"></div>{page}"#), check, "font");
    refuse(&format!("<div>{page}</div>"), check, "font");
    refuse(
        &page
            .replace("display:flex", "display:block")
            .replace("stretch", "auto"),
        check,
        "font",
    );
}
