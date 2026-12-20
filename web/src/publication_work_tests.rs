use crate::{census::Census, plan::Plan};

#[test]
fn routed_arm_is_emitted_once_per_document_regardless_of_local_slot_count() {
    for count in [2, 16] {
        let mut source = String::from(
            r#"routes nav:
  home "/":
    detail "/studio/:id"
component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      if top(nav).name == "home":
"#,
        );
        for i in 0..count {
            source.push_str(&format!("        Counter{i}()\n"));
        }
        for i in 0..count {
            source.push_str(&format!(
                r#"component Counter{i}:
  state count = 0
  action add:
    count = count + 1
  view:
    button count.toString() press=add
"#
            ));
        }
        let (_temp, request) = crate::regressions_tests::fixture(&source);
        let mut census = Census::default();
        let site = crate::prepare_recorded(&request, &mut census).unwrap();
        for path in ["index.html", "routes/1.html"] {
            let html = std::str::from_utf8(&site.files[path]).unwrap();
            assert_eq!(html.matches("routeWrite(").count(), count + 1, "{path}");
        }
        assert_eq!(
            census.publication_work.arm_emissions.get(),
            4,
            "two arms in two documents with {count} local slots"
        );
    }
}

#[test]
fn release_buttons_scan_for_handlers_and_route_input_once_per_plan() {
    for count in [4, 32] {
        let mut source = String::from(
            r#"routes nav:
  tab home "/"
  tab other "/other"
component App:
  action pick(tab: string):
    nav = select(nav, tab)
  view:
    main navigationKey=top(nav).id.toString():
"#,
        );
        for i in 0..count {
            source.push_str(&format!(
                r#"      button "Pick {i}" press=pick("other")
"#
            ));
        }
        source.push_str("      text top(nav).url\n");
        let (_temp, mut request) = crate::regressions_tests::fixture(&source);
        request.development = false;
        let mut census = Census::default();
        let entry = request.app.join("app.contract").canonicalize().unwrap();
        let compiled = crate::compile_publication(&entry, &mut census).unwrap();
        let site = crate::prepare_checked(&request, &mut census, Some(&compiled)).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert_eq!(
            html.matches("press:e=>{e.stopPropagation();turn(").count(),
            count
        );
        let work = &census.publication_work;
        assert_eq!(
            (
                work.handler_node_visits.get(),
                work.route_handler_visits.get(),
                work.route_binding_visits.get(),
            ),
            (2 * count + 2, count, compiled.0.bindings.len()),
            "{count} buttons"
        );
    }
}

#[test]
fn lowering_a_page_visits_each_action_body_once_for_membership() {
    for count in [4, 32] {
        let mut source = String::from("component App:\n  state count = 0\n");
        for i in 0..count {
            source.push_str(&format!("  action add{i}:\n    count = count + {i}\n"));
        }
        source.push_str("  view:\n    column:\n");
        for i in 0..count {
            source.push_str(&format!("      button count.toString() press=add{i}\n"));
        }
        let compiled = contract::compile(&source).unwrap();
        let plan = Plan::new(&compiled);
        assert_eq!(plan.actions.len(), count);
        for action in &plan.actions {
            crate::expr::expr(&plan, action.body).unwrap();
        }
        for binding in plan.bindings.iter() {
            crate::expr::expr(&plan, binding.expr).unwrap();
        }
        assert_eq!(plan.facts.publication_work.action_body_visits.get(), count);
    }
}

#[test]
fn initializer_admission_visits_one_declaration_per_slot() {
    for count in [4, 32] {
        let mut source = String::from("component App:\n");
        for i in 0..count {
            source.push_str(&format!("  state v{i} = {i}\n"));
        }
        source.push_str("  view:\n    text v0.toString()\n");
        let compiled = contract::compile(&source).unwrap();
        let plan = Plan::new(&compiled);
        let mut census = Census::default();
        for id in 0..count {
            assert_eq!(
                crate::resource::sources::initial(&plan, id, &mut census),
                id.to_string()
            );
        }
        assert_eq!(
            plan.facts.publication_work.initializer_visits.get(),
            count as usize
        );
    }
}

#[test]
fn repeated_components_stop_at_the_first_path_without_a_visit() {
    for depth in [2, 6] {
        let mut source = String::from(
            r#"routes nav:
  home "/":
    detail "/studio/:id"
component App:
  view:
    main navigationKey=top(nav).id.toString():
      if top(nav).name == "home":
        Level0()
        Level0()
"#,
        );
        for i in 0..depth - 1 {
            let child = i + 1;
            source.push_str(&format!("component Level{i}:\n  view:\n    column:\n      Level{child}()\n      Level{child}()\n"));
        }
        source.push_str(&format!(
            r#"component Level{}:
  state count = 0
  state label = "Label"
  action add:
    count = count + 1
  view:
    column:
      text label
      button count.toString() press=add
"#,
            depth - 1
        ));
        let compiled = contract::compile(&source).unwrap();
        let plan = Plan::new(&compiled);
        assert_eq!(plan.component_defs.len(), depth);
        let slots = crate::routes::InstanceSlots::select(&plan, true, true).unwrap();
        assert!(slots.ordinary && !slots.keeps());
        assert_eq!(plan.facts.publication_work.owner_paths.get(), 1);
    }
}

#[test]
fn development_routes_share_the_codec_scope_and_selection_table() {
    for count in [4, 16] {
        let mut source = String::from("routes nav:\n  home \"/\" render=build\n");
        for i in 1..count {
            source.push_str(&format!("  page{i} \"/r{i}\" render=build\n"));
        }
        source.push_str("component App:\n  view:\n    text top(nav).url\n");
        let (_temp, request) = crate::regressions_tests::fixture(&source);
        let mut census = Census::default();
        let site = crate::prepare_recorded(&request, &mut census).unwrap();
        for i in 1..count {
            let html = std::str::from_utf8(&site.files[&format!("r{i}/index.html")]).unwrap();
            assert!(html.contains(&format!(">/r{i}<")));
        }
        let work = &census.publication_work;
        assert_eq!(work.selection_tables.get(), 1);
        assert_eq!(work.route_hash_rows.get(), count);
        assert_eq!(
            (work.codec_builds.get(), work.scope_key_builds.get()),
            (1, 1)
        );
    }
}
