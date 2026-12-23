use super::*;

#[test]
fn short_circuit_guards_count_operands_separately_from_boolean_arguments() {
    for count in [31, 32] {
        let params: Vec<_> = (0..count).map(|i| format!("p{i}")).collect();
        let signature = params.join(": bool, ");
        let condition = params.join(" && ");
        let arguments = ", enabled".repeat(count - 1);
        let source = format!(
            r#"fn show({signature}: bool) -> bool = {condition}

component App:
  state query = " "
  state enabled = true
  view:
    text "Lake" filter=(show(query.trim().isEmpty(){arguments}) ? "none" : "blur(2px)")
"#
        );
        check_filter_mount(&plan(&source), true);
    }
}

#[test]
fn view_local_inputs_use_the_evaluator_call_limit() {
    let mut body = String::from(
        "component App:\n  state offset = 2\n  view:\n    column:\n      let x1 = offset + 1\n",
    );
    for n in 2..=65 {
        body.push_str(&format!("      let x{n} = x{} + 1\n", n - 1));
        if matches!(n, 31 | 32 | 64 | 65) {
            let p = plan(&format!(
                r#"{body}      text "Lake" filter=(x{n} > 0 ? "none" : "blur(2px)")"#
            ));
            check_filter_mount(&p, n <= 64);
        }
        if n >= 64 {
            for condition in ["i == 0", "item > 0"] {
                let p = plan(&format!(
                    r#"{body}      for item, i in [x{n}] key=i:
        text "Lake" filter=({condition} ? "none" : "blur(2px)")"#
                ));
                check_filter_mount(&p, n == 64);
            }
            let p = plan(&format!(
                r#"{body}      match some(x{n}):
        some(item):
          text "Lake" filter=(item > 0 ? "none" : "blur(2px)")
        none:
          text "Peak""#
            ));
            check_filter_mount(&p, n == 64);
        }
    }
}

#[test]
fn a_filter_reads_initialized_slots_and_captured_props_without_another_call() {
    let mut body = String::from("state s0 = value\n");
    for i in 1..256 {
        body.push_str(&format!("  state s{i} = s{} + 1\n", i - 1));
    }
    body.push_str("  view:\n    column:\n      let x1 = s255 + value\n");
    for i in 2..=64 {
        body.push_str(&format!("      let x{i} = x{} + 1\n", i - 1));
    }
    body.push_str(r#"      text "Lake" filter=(x64 > 0 ? "none" : "blur(2px)")"#);
    check_blur_caller("number", ["2", "1", "false"], &body);
}

#[test]
fn a_lazy_prop_enters_the_caller_at_the_next_call_depth() {
    let mut src = String::from(
        "component App:\n  view:\n    column:\n      Panel(value=1)\n      Panel(value=2)\ncomponent Panel(value: number):\n  view:\n    column:\n      let x1 = value + 1\n",
    );
    for i in 2..=64 {
        src.push_str(&format!("      let x{i} = x{} + 1\n", i - 1));
        if i >= 63 {
            let card =
                format!(r#"{src}      text "Lake" filter=(x{i} > 0 ? "none" : "blur(2px)")"#);
            let p = contract::compile_at_tier(&card, contract::ComponentTier::Frames).unwrap();
            assert_eq!(p.component_uses.len(), 2);
            assert!(exact_core_regions::template::component_scopes(&p)
                .iter()
                .all(|s| !s.captured));
            check_filter_mount(&p, i == 63);
        }
    }
}

#[test]
fn each_row_subject_starts_its_own_chain_of_reads() {
    let mut src = String::from("component App:\n  state seed = 1\n  view:\n    column:\n");
    let mut input = String::from("seed");
    for r in 0..6 {
        let indent = "  ".repeat(3 + r);
        for i in 0..40 {
            let name = format!("x{r}n{i}");
            src.push_str(&format!("{indent}let {name} = {input} + 1\n"));
            input = name;
        }
        src.push_str(&format!(
            "{indent}for row{r}, i{r} in [{input}] key=i{r}:\n"
        ));
        input = format!("row{r}");
    }
    src.push_str(&format!(
        r#"{}text "Lake" filter=({input} > 0 ? "none" : "blur(2px)")"#,
        "  ".repeat(9)
    ));
    check_filter_mount(&plan(&src), true);
}

#[test]
fn a_blur_choice_can_return_an_inlined_enum_argument() {
    for effect in [r#""blur(4px)""#, r#"(query == "" ? "blur(4px)" : "none")"#] {
        let mut p = plan(&format!(
            r#"component App:
  state query = " "
  state other: enum<"none", "blur(6px)"> = "none"
  view:
    Card(query=query, effect={effect})
component Card(query: string, effect: enum<"none", "blur(4px)">):
  view:
    text "Lake" filter=(query.trim().isEmpty() ? "none" : effect)
"#
        ));
        assert!(p.component_defs.is_empty());
        let arg = p
            .derives
            .iter()
            .position(|row| !p.type_(row.ty).fields.is_empty())
            .unwrap();
        check_filter_mount(&p, true);
        p.derives[arg].ty = p.slots[1].ty;
        check_filter_mount(&p, false);
    }
}

#[test]
fn a_named_empty_prefix_does_not_raise_the_concatenation_bound() {
    let concat = "INPUT.concat(names)";
    for (prefix, nonempty, subject) in [
        ("names.slice(0, 0)", "names.slice(0, 1)", concat),
        (
            "some(names.slice(0, 0))",
            "some(names.slice(0, 1))",
            "match INPUT { case some(xs) => xs.concat(names), case none => names }",
        ),
        (r#"[].map(x => "Lake")"#, r#"[1].map(x => "Lake")"#, concat),
        (
            "match none { case some(x) => names.slice(0, 0), case none => [] }",
            "names.slice(0, 1)",
            concat,
        ),
    ] {
        for input in [prefix, "prefix", "alias"] {
            let rows = subject.replace("INPUT", input);
            let mut p = plan(&format!(
                r#"component App:
  state names: string[2] = ["Lake"]
  derive prefix = {prefix}
  derive alias = prefix
  derive rows = {rows}
  derive nonempty = {nonempty}
  view:
    column:
      for name, i in rows key=i:
        text name filter=(i == 0 ? "none" : "blur(2px)")
"#
            ));
            assert_eq!(p.list_maximum(p.derives[2].ty).unwrap().get(), 2);
            check_filter_mount(&p, true);
            p.derives[0].body = p.derives[3].body;
            check_filter_mount(&p, input == prefix);
        }
    }
}

#[test]
fn an_empty_row_source_keeps_the_type_supplied_by_a_callback_or_match() {
    for (rows, guard) in [
        (r#"[].map(x => "Lake")"#, r#"name == """#),
        (r#"[].map(x => x == "Lake")"#, "name"),
        (
            r#"[].map(x => "Lake").map(s => s.trim())"#,
            "name.isEmpty()",
        ),
        ("[].map(x => x == x)", "name"),
        ("[].map(x => x > x)", "name"),
        ("[].map(x => -x > 0)", "name"),
        ("[].map(x => x + x).concat([1])", "name == 0"),
        (
            r#"[].map(x => x + "Hill").concat(["Lake"])"#,
            r#"name == """#,
        ),
        ("[].map(x => !x).concat([true])", "name"),
        ("[].map(x => x && true)", "name"),
        ("[].map(x => x && x)", "name"),
        (
            r#"(match none { case some(x) => ["Hill"], case none => [] })"#,
            r#"name == """#,
        ),
        (
            r#"(match first([]) { case some(x) => ["Lake"], case none => [] }).map(s => s.trim())"#,
            "name.isEmpty()",
        ),
        (r#"[].map(x => x).concat(["Lake"])"#, r#"name == """#),
        ("[].map(x => Entry(name=x).name)", "name.isEmpty()"),
        ("[].map(x => clean(x))", "name.isEmpty()"),
        ("[].map(x => label(x))", "name.isEmpty()"),
        ("[].map(x => lines(x)).flat()", "name.isEmpty()"),
        ("[].map(x => hint(x))", "name.isEmpty()"),
        ("[].map((x, i) => i)", "name == 0"),
        (r#"[].map(x => ["Lake"]).flat()"#, "name.trim().isEmpty()"),
    ] {
        let source = format!(
            r#"type Entry = {{ name: string }}
fn clean(x: string) -> string = x.trim()
fn label(x: Entry) -> string = x.name
fn lines(xs: string[]) -> string[] = xs.map(x => x.trim())
fn hint(x: string?) -> string = x ?? "Lake"
component App:
  derive wrong = [1].map(x => [x])
  view:
    column:
      for name, i in {rows} key=i:
        text "Lake" filter=({guard} ? "none" : "blur(2px)")
"#
        );
        let mut p = plan(&source);
        check_filter_mount(&p, true);
        p.regions[0].subject = p.derives[0].body;
        check_filter_mount(&p, false);

        let mut units = exact_plan::asm::Asm::new();
        units.simple(Opcode::Unit).list(1);
        replace_row_source(&mut p, units);
        p.regions[0].subject = p.derives[0].body;
        check_filter_mount(&p, false);
    }
}

#[test]
fn a_filter_keeps_the_item_type_of_a_zero_length_slice() {
    for end in [0, 1] {
        for call in ["", " && query.trim().isEmpty()"] {
            let source = format!(
                r#"component App:
  state names = ["Lake"]
  state query = " "
  view:
    column:
      for name, i in names.slice(0, {end}) key=i:
        text name filter=(name == ""{call} ? "none" : "blur(2px)")
"#
            );
            check_filter_mount(&plan(&source), true);
        }
    }
}

#[test]
fn a_blur_guard_compares_numeric_items_with_known_values_or_bounds() {
    for rows in ["[1]", "[[1, 2], [3]].map(xs => xs.length)"] {
        let mut p = plan(&format!(
            r#"component App:
  state query = " "
  state wrong = ["1"]
  view:
    column:
      for n, i in {rows} key=i:
        text "Lake" filter=(n == 1 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#
        ));
        check_filter_mount(&p, true);
        p.regions[0].subject = p.slots[1].init;
        check_filter_mount(&p, false);
    }
}

fn counted_rows(declarations: &str, rows: &str) -> Plan {
    plan(&format!(
        r#"{declarations}
component App:
  state query = " "
  derive rows = {rows}
  view:
    column:
      for item, i in rows key=i:
        text "Lake" filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#
    ))
}

#[test]
fn an_index_guard_counts_tagged_rows_with_an_inactive_unit_payload() {
    let mut p = counted_rows("enum Item = Ready | Pending(token: unit)", "[Item.Ready]");
    check_filter_mount(&p, true);
    let rows = &p.derives[0];
    let tag = exact_plan::bytecode::instructions_of(p.code_at(rows.body))
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(tag.op, Opcode::Str);
    let mut wrong = exact_plan::asm::Asm::new();
    wrong
        .str(exact_plan::StrId(tag.args[0] as u32))
        .number(0.)
        .record(p.type_(rows.ty).elem.unwrap())
        .list(1);
    replace_row_source(&mut p, wrong);
    check_filter_mount(&p, false);
}

#[test]
fn an_index_guard_does_not_limit_the_depth_of_the_values_it_counts() {
    for depth in [31, 32, 62] {
        let rows = |n| format!("{}{n}{}", "[".repeat(depth), "]".repeat(depth));
        for subject in [
            rows(1),
            format!("query.isEmpty() ? {} : {}", rows(1), rows(2)),
        ] {
            check_filter_mount(&counted_rows("", &subject), true);
        }
    }
}

#[test]
fn an_index_guard_can_count_computed_lists() {
    let numbers = vec!["0"; 33].join(", ");
    for subject in [
        format!("[{numbers}, query.isEmpty() ? 1 : 2]").as_str(),
        format!("[query.isEmpty() ? 1 : 2, {numbers}]").as_str(),
        r#"data.filter(name => name != "")"#,
        r#"data.filter(s => s.isEmpty() ? false : s == query).map(s => s.trim())"#,
        "data.slice(0, data.length)",
        "sortBy(data, name => name)",
        r#"sortBy(sortBy(data, name => name), name => name.isEmpty() ? 0 : name.length, "desc")"#,
        "data.map(name => sortBy(data, other => other == name ? 1 : 2)).flat()",
        "range(data.length + 1)",
        "range(count + 1)",
        "range(max(1, sum([count, 2])))",
        "data.isEmpty() ? data : data.slice(0, 1)",
        "data.isEmpty() ? [] : data",
        "data.isEmpty() ? data : data.map(name => name.trim())",
        r#"data.join(",").split(",")"#,
        "data.concat(data)",
        "data.map(name => [name]).flat()",
        r#"data == ["Lake"] ? data : ["Rock"]"#,
        "match maybe { case some(rows) => rows, case none => data }",
        "match (query.isEmpty() ? some(data) : none) { case some(xs) => xs, case none => data }",
        r#"match (query.isEmpty() ? some(["Lake"]) : some(data)) { case some(xs) => xs, case none => data }"#,
        "match (query.isEmpty() ? maybe : some(data)) { case some(xs) => xs, case none => data }",
        "match first(data) { case some(name) => [name], case none => data }",
        "[none ?? 1]",
        "match first([]) { case some(name) => [name], case none => data }",
        "match first([]) { case some(x) => [Entry(name=x, names=[x]).name], case none => data }",
        "match first(data.map(s => s)) { case some(n) => [n], case none => data }",
        "match data.map(s => s.length).at(0) { case some(n) => range(n), case none => [] }",
        "match first(entries.map(row => row.names)) { case some(ns) => ns, case none => data }",
        "match first([[query]]) { case some(ns) => ns, case none => data }",
        "query.isEmpty() ? data : data.map(s => s.isEmpty() ? query : s)",
        "data.map(s => data.map(t => s + t)).flat()",
        "data.map(s => some(s)).map(opt => match opt { case some(x) => x, case none => query })",
        "data.map(s => [[s]]).flat().flat()",
        "match first([[query]].flat()) { case some(s) => [s], case none => data }",
        "match first(entries) { case some(row) => [row.name], case none => data }",
        "match entries.at(0) { case some(row) => row.names, case none => data }",
        "match data.at(0) { case some(name) => [name], case none => [] }",
        "[query.trim()]",
        r#"query.trim().split(" ")"#,
        r#"query.replaceAll(" ", "-").split("-")"#,
        r#"(42).toFixed(2).split(".")"#,
        "match parseNumber(query) { case some(n) => range(n), case none => [1] }",
        r#"[formatTime(1000, 0, "short")]"#,
        r#"data.map(s => formatNumber(s.length, "currency", "USD"))"#,
        r#"[formatNumber(count, "decimal", 2)]"#,
        r#"[formatDay(count, 0, 0, "day")]"#,
        r#"[formatDate(1000, 0, "medium"), formatDate("2025-05-03", 0, "iso")]"#,
        r#"match calendarDiff("2000-01-01", "2003-01-01", "years") { case some(n) => range(n), case none => [] }"#,
        "[performanceNow()]",
        r#"[Entry(name="Lake", names=data)]"#,
    ] {
        let p = plan(&format!(
            r#"type Entry = {{ name: string, names: string[] }}
component App:
  state entries = [Entry(name="Lake", names=["Peak"])]
  state data: string[] = ["Lake", "Rock"]
  state query = " "
  state maybe: string[]? = some(["Lake"])
  derive count = data.length
  derive names = {subject}
  view:
    column:
      for name, i in names key=i:
        text "Lake" filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#
        ));
        check_filter_mount(&p, true);
    }
}

#[test]
fn an_index_guard_counts_rows_selected_by_resource_status() {
    for subject in [
        "item.names",
        r#"current(item) ? item.names : ["Wait"]"#,
        r#"pending(item) ? ["Wait"] : item.names"#,
        r#"failed(item) ? ["Error"] : item.names"#,
        "match failure(item) { case some(e) => [e.message], case none => item.names }",
    ] {
        let source = format!(
            r#"type Result = {{ names: string[] }}
component App:
  state query = ""
  resource item = get() as shape Result
  derive rows = {subject}
  view:
    column:
      for row, i in rows key=i:
        text row filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#
        );
        let p = plan(&source);
        check_filter_mount(&p, true);
        if subject.contains("failure(item)") {
            let alias = source.replace("failure(item)", "last").replace(
                "  derive rows",
                "  derive last = failure(item)\n  derive rows",
            );
            check_filter_mount(&plan(&alias), true);
            let mut bad = p;
            let code = bad.derives[0].body;
            let field = exact_plan::bytecode::instructions_of(bad.code_at(code))
                .map(Result::unwrap)
                .find(|i| i.op == Opcode::Field)
                .unwrap();
            assert_eq!(field.args[0], 1);
            bad.code.to_mut()[code.offset as usize + field.pc + 1] = 3;
            check_filter_mount(&bad, false);
        }
    }
}

#[test]
fn an_index_guard_counts_routes_from_the_declared_router() {
    for subject in [
        "stack(nav)",
        r#"params(nav, "id")"#,
        r#"stack(push(nav, "/notes/4")).map(entry => entry.name)"#,
        "range(depth(nav))",
        r#"[fragment(top(nav)), searchParam(top(nav), "q"), top(nav).params.id]"#,
    ] {
        let mut p = plan(&format!(
            r#"routes nav:
  notes "/":
    note "/notes/:id"
  notfound

type Row = {{ name: string }}
component App:
  state wrong = Row(name="Lake")
  state query = ""
  derive names = {subject}
  view:
    column:
      for name, i in names key=i:
        text "Lake" filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#
        ));
        check_filter_mount(&p, true);
        let body = p.derives[0].body;
        let load = exact_plan::bytecode::instructions_of(p.code_at(body))
            .map(Result::unwrap)
            .find(|step| step.op == Opcode::LoadSlot)
            .unwrap();
        assert_eq!(load.args[0], u64::from(p.router.unwrap().0));
        let wrong = p
            .slots
            .iter()
            .position(|s| p.str(s.name) == "wrong")
            .unwrap();
        p.code.to_mut()[body.offset as usize + load.pc + 1] = wrong as u8;
        check_filter_mount(&p, false);
    }
}

#[test]
fn an_index_source_can_only_compare_compatible_lists_for_equality() {
    let mut p = plan(
        r#"component App:
  state first = ["Lake"]
  state second = ["Peak"]
  state numbers = [2]
  state query = ""
  derive names = first == second ? first : ["Hill"]
  view:
    column:
      for name, i in names key=i:
        text "Lake" filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#,
    );
    check_filter_mount(&p, true);
    let body = p.derives[0].body;
    let ops: Vec<_> = exact_plan::bytecode::instructions_of(p.code_at(body))
        .map(Result::unwrap)
        .collect();
    let second = &ops[1];
    let compare = &ops[2];
    assert_eq!((second.op, second.args[0]), (Opcode::LoadSlot, 1));
    assert_eq!(compare.op, Opcode::Eq);
    let start = body.offset as usize;
    p.code.to_mut()[start + compare.pc] = Opcode::Lt as u8;
    check_filter_mount(&p, false);
    p.code.to_mut()[start + compare.pc] = Opcode::Eq as u8;
    p.code.to_mut()[start + second.pc + 1] = 2;
    check_filter_mount(&p, false);
}

#[test]
fn an_index_source_checks_the_inputs_to_list_calls() {
    for (initial, invalid, derive) in [
        (
            r#"Entry(names=["Lake"])"#,
            "Other(count=1)",
            r#"(query.isEmpty() ? source : Entry(names=["Hill"])).names"#,
        ),
        ("2", r#""no""#, "range(source)"),
        ("2", r#""no""#, "[1, 2].includes(source) ? [1] : []"),
        ("2", r#""no""#, "[1, 2].indexOf(source) >= 0 ? [1] : []"),
        ("true", "2", r#"["Lake"].filter(s => source)"#),
        (r#"["Lake"]"#, "2", "Entry(names=source).names"),
        (r#"["Lake"]"#, "[2]", "Entry(names=source).names"),
        (r#"["Lake"]"#, "[2]", "source.map(x => x.trim())"),
        (r#"["Lake"]"#, "[2]", "source.map(x => Entry(names=[x]))"),
        ("2", "false", r#"[formatTime(source, 0, "short")]"#),
        ("2", "false", r#"[formatNumber(source, "decimal")]"#),
        ("2", "true", r#"[formatDate(source, 0, "medium")]"#),
        ("2", "true", r#"[formatDay(0, source, 0, "day")]"#),
        (
            r#""2025-01-02""#,
            "1",
            r#"match calendarDiff(source, "2025-06-01", "months") { case some(n) => range(n), case none => [] }"#,
        ),
        (
            r#"["Lake"]"#,
            "2",
            "match some(source) { case some(xs) => xs, case none => [] }",
        ),
        (r#""A,B""#, "1", r#"source.split(",")"#),
        ("[2]", r#"["no"]"#, "range(sum(source))"),
        (
            "[2]",
            r#"["no"]"#,
            "match first(source.map(n => n)) { case some(n) => range(n), case none => [] }",
        ),
        (
            "[2]",
            r#"["no"]"#,
            "match some(source) { case some(xs) => range(sum(xs)), case none => [] }",
        ),
        (
            "2",
            "false",
            "match [1].at(source) { case some(x) => [x], case none => [] }",
        ),
        (r#"[["A"]]"#, r#"["A"]"#, "source.flat()"),
        ("[2]", r#"["no"]"#, "source.concat([1])"),
        (
            "[2]",
            "4",
            "match first(source) { case some(x) => [x], case none => [] }",
        ),
        (
            "[2]",
            "4",
            "match source.at(0) { case some(x) => [x], case none => [] }",
        ),
    ] {
        let mut p = plan(&format!(
            r#"type Entry = {{ names: string[] }}
type Other = {{ count: number }}
component App:
  state source = {initial}
  state wrong = {invalid}
  state query = ""
  derive names = {derive}
  view:
    column:
      for name, i in names key=i:
        text "Lake" filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#
        ));
        check_filter_mount(&p, true);
        let body = p.derives[0].body;
        let load = exact_plan::bytecode::instructions_of(p.code_at(body))
            .map(Result::unwrap)
            .find(|s| s.op == Opcode::LoadSlot && s.args[0] == 0)
            .unwrap();
        p.code.to_mut()[body.offset as usize + load.pc + 1] = 1;
        check_filter_mount(&p, false);
    }
}

#[test]
fn a_row_source_unwraps_only_the_present_option() {
    let mut p = plan(
        r#"component App:
  state maybe: string[]? = none
  state query = ""
  derive names = match maybe { case some(xs) => xs, case none => ["Peak"] }
  view:
    column:
      for name, i in names key=i:
        text name filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#,
    );
    check_filter_mount(&p, true);
    let mut asm = exact_plan::asm::Asm::new();
    asm.load_slot(exact_plan::SlotsId(0)).simple(Opcode::Unwrap);
    replace_row_source(&mut p, asm);
    check_filter_mount(&p, false);
    let mut bypass = exact_plan::asm::Asm::new();
    let unwrap = bypass.label();
    let missing = bypass.label();
    let end = bypass.label();
    bypass
        .load_slot(exact_plan::SlotsId(0))
        .bool(false)
        .jump_if_false(unwrap)
        .jump_if_none(missing)
        .place(unwrap)
        .simple(Opcode::Unwrap)
        .jump(end)
        .place(missing)
        .simple(Opcode::Pop)
        .list(0)
        .place(end);
    replace_row_source(&mut p, bypass);
    check_filter_mount(&p, false);
}

fn replace_row_source(p: &mut Plan, asm: exact_plan::asm::Asm) {
    let bytes = asm.finish();
    p.derives[0].body = Code {
        offset: p.code.len() as u32,
        len: bytes.len() as u32,
    };
    p.code.to_mut().extend(bytes);
}

#[test]
fn a_row_source_sorts_with_one_key_per_item() {
    let mut p = plan(
        r#"component App:
  state names = ["Lake", "Hill"]
  state other = ["Peak"]
  state query = ""
  derive sorted = sortBy(names, name => name)
  view:
    column:
      for name, i in sorted key=i:
        text name filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#,
    );
    check_filter_mount(&p, true);
    let mut asm = exact_plan::asm::Asm::new();
    let end = asm.label();
    asm.load_slot(exact_plan::SlotsId(0))
        .bind_local()
        .load_slot(exact_plan::SlotsId(1))
        .bind_local()
        .load_local(0)
        .load_local(1)
        .each_item(Opcode::Map, end)
        .load_local(2)
        .place(end)
        .bool(false)
        .call(Stdlib::SortBy)
        .drop_local()
        .drop_local();
    replace_row_source(&mut p, asm);
    check_filter_mount(&p, false);
}

#[test]
fn an_index_guard_checks_the_payloads_its_list_producer_uses() {
    for (ty, args, source) in [
        ("number[]", ["[2]", "[1]", r#"["no"]"#], "range(sum(value))"),
        (
            "number?",
            ["some(2)", "none", r#"some("no")"#],
            "match value { case some(n) => range(n), case none => [] }",
        ),
        ("number[][]", ["[[2]]", "[[1]]", "[2]"], "value.flat()"),
    ] {
        check_blur_prop(
            ty,
            args,
            &format!(
                r#"column:
      for row, i in {source} key=i:
        text "Lake" filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")"#
            ),
        );
    }
}

#[test]
fn an_index_checks_the_value_written_to_a_local_slot() {
    check_index_local("string[]", [r#"["Lake"]"#, "[]", "[2]"], "local");
}

#[test]
fn an_index_checks_the_enum_written_to_a_local_slot() {
    check_index_local(
        r#"enum<"Lake", "Hill">"#,
        [r#""Lake""#, r#""Hill""#, r#""Moon""#],
        "[local]",
    );
}

#[test]
fn an_index_checks_the_maximum_of_a_local_list() {
    check_index_local(
        "number[2]",
        ["[2]", "[1]", "[1, 2, 3]"],
        "range(sum(local))",
    );
}

#[test]
fn an_index_checks_the_members_of_a_stored_enum_list() {
    check_index_local(
        r#"enum<"Lake", "Hill">[]"#,
        [r#"["Lake"]"#, r#"["Lake", "Hill"]"#, r#"["Hill", "Moon"]"#],
        "local",
    );
}

#[test]
fn stored_row_inputs_keep_their_bounds_through_list_calls() {
    for input in [
        "range(3)",
        "range(min(sample.length, 3))",
        "sample.filter(n => n > 0).map(n => n + 1)",
        "sortBy(sample, n => n)",
        "[1, 2].concat([3])",
        "[1, 2, 3, 4].slice(1, 4)",
        "[[1], [2, 3]].flat()",
        "show ? sample : [1, 2, 3]",
    ] {
        check_index_local("number[3]", ["[2]", input, "[1, 2, 3, 4]"], "local");
    }
}

fn check_index_local(ty: &str, args: [&str; 3], rows: &str) {
    check_blur_caller(
        ty,
        args,
        &format!(
            r#"state local: {ty} = value
  view:
    column:
      for row, i in {rows} key=i:
        text "Lake" filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")"#
        ),
    );
}

#[test]
fn an_index_source_checks_records_supplied_through_local_state() {
    let mut p = contract::compile_at_tier(
        r#"type Group = { names: string[] }
type Other = { count: number }
component App:
  state group = Group(names=["Lake"])
  state wrong = Other(count=2)
  state show = false
  view:
    column:
      Panel(seed=group)
      if show:
        Panel(seed=group)
component Panel(seed: Group):
  state local = seed
  view:
    column:
      for name, i in local.names key=i:
        text name filter=(i > 0 && " ".trim().isEmpty() ? "none" : "blur(2px)")
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    check_filter_mount(&p, true);
    p.args[p.component_uses[1].args.start as usize].expr = p.slots[1].init;
    check_filter_mount(&p, false);
}

#[test]
fn an_index_guard_checks_captured_filter_arguments_in_hidden_callers() {
    check_blur_prop(
        "bool",
        ["true", "false", "2"],
        r#"column:
      for name, i in ["Lake"].filter(s => value) key=i:
        text name filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")"#,
    );
}

#[test]
fn a_blur_guard_accepts_record_arguments_only_with_the_declared_payload() {
    let label = r#"text "Lake" filter=(entry.name.trim().isEmpty() ? "none" : "blur(2px)")"#;
    for (ty, empty, full, wrong, view) in [
        (
            "Entry[]",
            "[]",
            "[row]",
            "[other]",
            format!("for entry, i in value key=i:\n        {label}"),
        ),
        (
            "Entry?",
            "none",
            "some(row)",
            "some(other)",
            format!("match value:\n        some(entry):\n          {label}\n        none:\n          text \"Clear\""),
        ),
    ] {
        let source = format!(
            r#"type Entry = {{ name: string }}
type Other = {{ count: number }}
component App:
  state row = Entry(name="Lake")
  state other = Other(count=2)
  state wrong = {wrong}
  state visible = false
  view:
    column:
      Panel(value={full})
      if visible:
        Panel(value={empty})
component Panel(value: {ty}):
  view:
    column:
      {view}
"#
        );
        for argument in [full.to_string(), full.replace("row", r#"Entry(name="Hill")"#)] {
            let mut p = contract::compile_at_tier(
                &source.replace(full, &argument),
                contract::ComponentTier::Frames,
            )
            .unwrap();
            check_filter_mount(&p, true);
            let hidden = p.component_uses[1].args.start as usize;
            p.args[hidden].expr = p.slots[2].init;
            check_filter_mount(&p, false);
        }
    }
}

#[test]
fn an_empty_container_can_supply_a_nested_row_input() {
    check_blur_prop(
        "string[][]",
        [r#"[["Lake"]]"#, "[]", "[[2]]"],
        r#"column:
      for group, i in value key=i:
        for name, j in group key=j:
          text query filter=(name.trim().isEmpty() ? "none" : "blur(2px)")"#,
    );
    check_blur_prop(
        "string[]?",
        [r#"some(["Lake"])"#, "none", "some([2])"],
        r#"column:
      match value:
        some(group):
          for name, i in group key=i:
            text query filter=(name.trim().isEmpty() ? "none" : "blur(2px)")
        none:
          text "Clear""#,
    );
}

#[test]
fn an_inner_index_reads_the_outer_list_element() {
    let source = r#"type Group = { names: string[] }
component App:
  state groups: Group[] = [Group(names=["Lake"])]
  state wrong = [2]
  state shown = false
  view:
    column:
      Panel(groups=groups)
      if shown:
        Panel(groups=groups)
component Panel(groups: Group[]):
  view:
    column:
      for group, outer in ROWS key=outer:
        for name, i in group.names key=i:
          text name filter=(i > 0 && " ".trim().isEmpty() ? "none" : "blur(2px)")
"#;
    for (rows, uses_groups) in [
        ("groups", true),
        ("groups.map(g => g)", true),
        ("groups.map(g => Group(names=g.names))", true),
        ("groups.slice(0, 1)", true),
        ("groups.filter(g => true)", true),
        ("sortBy(groups, g => g.names.length)", true),
        (r#"[Group(names=["Lake"])]"#, false),
    ] {
        let mut p = contract::compile_at_tier(
            &source.replace("ROWS", rows),
            contract::ComponentTier::Frames,
        )
        .unwrap();
        check_filter_mount(&p, true);
        assert_eq!(p.component_uses.len(), 2);
        let caller = p.component_uses[1].args;
        assert_eq!(caller.len, u32::from(uses_groups));
        if uses_groups {
            p.args[caller.start as usize].expr = p.slots[1].init;
            check_filter_mount(&p, false);
        }
    }
}

#[test]
fn an_index_guard_checks_the_list_it_counts() {
    for (argument, invalid) in [
        (r#"[" "]"#, "false"),
        (r#"sample.filter(name => name != "")"#, r#"some("Lake")"#),
        (r#"sample.slice(0, 1)"#, "-1"),
        (r#"show ? sample : ["Peak"]"#, r#""Lake".trim()"#),
        (
            r#"sample.map(name => name.trim())"#,
            r#""Lake".slice(0, 1)"#,
        ),
    ] {
        check_blur_prop(
            "string[]",
            [r#"["Lake"]"#, argument, invalid],
            r#"column:
      for name, i in value key=i:
        text name filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")"#,
        );
    }
}

#[test]
fn an_index_guard_checks_the_type_of_a_view_local_list() {
    let mut p = plan(
        r#"component App:
  state query = " "
  state wrong = [2]
  view:
    column:
      let items = ["Lake"]
      for row, i in items key=i:
        text "Lake" filter=(i == 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#,
    );
    check_filter_mount(&p, true);
    assert!(p.derives[0].unsettled);
    p.derives[0].body = p.slots[1].init;
    check_filter_mount(&p, false);
}

#[test]
fn an_index_guard_requires_the_list_type_of_each_caller() {
    for (ty, wrong) in [
        ("string[]", "[2]"),
        ("string[2]", r#"["Lake", "Peak", "Hill"]"#),
        (r#"enum<"Lake", "Peak">[]"#, r#"["Hill"]"#),
    ] {
        check_blur_prop(
            ty,
            [r#"["Lake"]"#, r#"["Peak"]"#, wrong],
            r#"column:
      for row, i in value key=i:
        text "Lake" filter=(i == 0 && query.trim().isEmpty() ? "none" : "blur(2px)")"#,
        );
    }
}

#[test]
fn an_index_guard_requires_a_list_on_both_paths() {
    let mut p = plan(
        r#"component App:
  state hidden: string? = none
  state names = ["Lake"]
  state active = true
  state query = ""
  state numbers = [2]
  derive shown = active ? names : ["Peak"]
  view:
    column:
      for name, i in shown key=i:
        text name filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#,
    );
    check_filter_mount(&p, true);
    let mut wrong = p.clone();
    assert!(!p.derives[0].unsettled);
    wrong.derives[0].ty = p.slots[4].ty;
    check_filter_mount(&wrong, false);
    let body = p.derives[0].body;
    let slot = exact_plan::bytecode::instructions_of(p.code_at(body))
        .map(Result::unwrap)
        .find(|s| s.op == Opcode::LoadSlot && s.args[0] == 1)
        .unwrap();
    p.code.to_mut()[body.offset as usize + slot.pc + 1] = 0;
    check_filter_mount(&p, false);
    p.derives[0].body = p.slots[0].init;
    check_filter_mount(&p, false);
}

#[test]
fn an_index_guard_requires_a_list_field_in_the_hidden_caller() {
    check_blur_projection(
        "string[]",
        "number",
        r#"["Lake"]"#,
        "2",
        r#"for name, i in value key=i:
        text name filter=(i > 0 && " ".trim().isEmpty() ? "none" : "blur(2px)")"#,
    );
}

#[test]
fn repeated_indices_share_the_outer_subject_check() {
    let allocations = |copies| {
        let items = |index| vec![index; copies].join(", ");
        let p = plan(&format!(
            r#"component App:
  state names: string[] = []
  state query = ""
  view:
    column:
      for name, i in names key=i:
        for a, j in [{}] key=j:
          for b, k in [{}] key=k:
            for c, n in [{}] key=n:
              text "Lake" filter=(n > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#,
            items("i"),
            items("j"),
            items("k")
        ));
        let mut links = DYNAMIC.in_column(StyleColumn::Ios);
        links.native = Some(&native_tables::NativeTables::UIKIT_TEST);
        state::work_tests::allocations(|| {
            assert!(links.admit(&p).unwrap().missing.is_empty());
        })
    };
    let one = allocations(1);
    let eight = allocations(8);
    assert!(eight <= 2 * one, "{one} vs {eight}");
}
