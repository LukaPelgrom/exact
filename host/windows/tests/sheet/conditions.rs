use super::*;

#[test]
fn seeded_percent_binds_before_division_and_keeps_skipped_branches_lazy() {
    let app = open(
        "25\t=A1%\t=5/A1%\t=(A1+25)%\t=1-15%\n\
         =-10%\t=SUM(A1:A1)%\t=IF(1,50%,1/0%)\t=IF(0,%1,2)\t=100%%\n\
         =1/0%\t=ROUND(1.25,1)%\t=IF(50%>B1,1,0)\t=IF(0,A3%,2)\t=5%2",
    );
    for (cell, expected) in [
        ("B1", "0.25"),
        ("C1", "20"),
        ("D1", "0.5"),
        ("E1", "0.85"),
        ("A2", "-0.1"),
        ("B2", "0.25"),
        ("C2", "0.5"),
        ("D2", "#ERROR!"),
        ("E2", "0.01"),
        ("A3", "#DIV/0!"),
        ("B3", "0.013"),
        ("C3", "1"),
        ("D3", "2"),
        ("E3", "#ERROR!"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{cell}")).as_deref(),
            Some(expected),
            "{cell}"
        );
    }
}

#[test]
fn seeded_round_checks_decimal_ties_and_evaluates_only_the_chosen_branch() {
    let app = open(
        "=ROUND(1.005,2)\t=ROUND(-1.005,2)\t=ROUND(125,-1)\t=ROUND(-150,-2)\t=ROUND(0.00000015,7)\n\
         =ROUND(A1+1,1+1)\t=ROUND(25.6,0)\t=IF(0,ROUND(1/0,1),2)\t=ROUND(4/0,2)\t=ROUND(1,)\n\
         =IF(1,2,ROUND(1))\t=ROUND(SUM(A1:B1),0)\t=IF(ROUND(0.1+0.2,2)=0.3,1,0)\t=ROUND(-9.995,2)\t=ROUND(950,-2.9)",
    );
    for (address, expected) in [
        ("A1", "1.01"),
        ("B1", "-1.01"),
        ("C1", "130"),
        ("D1", "-200"),
        ("E1", "2e-7"),
        ("A2", "2.01"),
        ("B2", "26"),
        ("C2", "2"),
        ("D2", "#DIV/0!"),
        ("E2", "#ERROR!"),
        ("A3", "#ERROR!"),
        ("B3", "0"),
        ("C3", "1"),
        ("D3", "-10"),
        ("E3", "1000"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{address}")).as_deref(),
            Some(expected),
            "{address}"
        );
    }
}

#[test]
fn seeded_round_fills_and_reopens_each_fee_before_summing() {
    let original = include_str!("../../../../apps/sheet/Tickets.tsv").trim_end();
    let input = original
        .replace("=ROUND(D3*4.5%,2)", "")
        .replace("=ROUND(D4*4.5%,2)", "");
    let (mut app, rx) = open_with_wake(&input);
    click(&mut app, "E2");
    for _ in 0..2 {
        app.dispatch(
            Input::Stroke(
                "ArrowDown",
                Held {
                    shift: true,
                    ..Held::default()
                },
                false,
            ),
            |f, _| Ok(f),
        )
        .unwrap();
    }
    click(&mut app, "fill-down");
    settle(&mut app, &rx);
    let check = |app: &Display<Table>| {
        for (address, expected) in [
            ("E2", "0.59"),
            ("E3", "0.77"),
            ("E4", "-0.18"),
            ("E5", "1.18"),
            ("F5", "24.82"),
        ] {
            assert_eq!(
                app.host.text(&format!("value-{address}")).as_deref(),
                Some(expected),
                "{address}"
            );
        }
    };
    check(&app);
    let saved = export(&mut app);
    assert_eq!(saved, original);
    check(&open(&saved));
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), input);
}

#[test]
fn seeded_if_checks_syntax_before_reads_and_compares_unrounded_numbers() {
    let nested = format!("{}1{}", "IF(0,0,".repeat(25), ")".repeat(25));
    let huge = "9".repeat(170);
    let app = open(&format!(
        "={nested}\t=IF(A1,0,2+)\t{huge}\t=IF(C1*C1>0,1,0)\t=IF(1,3,C1*C1)\n\
         =0.1+0.2\t=IF(A2=0.3,1,0)\t=IF(1,1,{nested})\t=IF(2<>1,4,9)\t=IF(3>=3,5,0)"
    ));
    for (address, expected) in [
        ("A1", "#DEPTH!"),
        ("B1", "#ERROR!"),
        ("D1", "#NUM!"),
        ("E1", "3"),
        ("A2", "0.3"),
        ("B2", "0"),
        ("C2", "#DEPTH!"),
        ("D2", "4"),
        ("E2", "5"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{address}")).as_deref(),
            Some(expected),
            "{address}"
        );
    }
}

#[test]
fn seeded_if_recalculates_the_order_and_total_on_edit_and_undo() {
    let source = include_str!("../../../../apps/sheet/Restock.tsv").trim_end();
    let (mut app, rx) = open_with_wake(source);
    let check = |app: &Display<Table>, order, total| {
        assert_eq!(app.host.text("value-E2").as_deref(), Some(order));
        assert_eq!(app.host.text("value-F6").as_deref(), Some(total));
    };
    check(&app, "6", "52");
    click(&mut app, "B2");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let change = draft.replace(0..0, "14").unwrap().unwrap();
    app.deliver(app.targets().edit(change), |f, _| Ok(f))
        .unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    check(&app, "0", "28");
    let saved = export(&mut app);
    assert_eq!(saved, source.replacen("Pencils\t6", "Pencils\t14", 1));
    check(&open(&saved), "0", "28");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    check(&app, "6", "52");
}

#[test]
fn seeded_if_fill_translates_both_branches_without_spending_reads_on_skipped_ranges() {
    let mut table = String::from("1\t=IF(A1<$A$1,SUM(A1:A$512),a1)");
    for n in 2..=512 {
        table.push_str(&format!("\n{n}"));
    }
    let (mut app, rx) = open_with_wake(&table);
    click(&mut app, "B1");
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke("End", shift, false), |f, _| Ok(f))
        .unwrap();
    click(&mut app, "fill-down");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-B512").as_deref(), Some("512"));
    assert!(export(&mut app).ends_with("512\t=IF(A512<$A$1,SUM(A512:A$512),a512)"));

    let (mut app, rx) = open_with_wake("2\t=if(0,Z1,A1)\t");
    click(&mut app, "B1");
    app.dispatch(Input::Stroke("ArrowRight", shift, false), |f, _| Ok(f))
        .unwrap();
    click(&mut app, "fill-right");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-C1").as_deref(), Some("2"));
    assert!(export(&mut app).ends_with("=if(0,AA1,B1)"));
}

#[test]
fn seeded_if_only_reads_the_selected_branch_but_parses_both() {
    let app = open(concat!(
        "5\t0\tlabel\t=IF(A1>B1,7,1/B1)\t=IF(B1,C1,8)\t=IF(1,F1,0)\n",
        "=IF(A1<=5,2*3,A2)\t=IF(1<>1,F1,9)\t=IF(2>=3,0,F1)\t=IF(1,2,3+)\t=IF(0,1)\t=IF(1,0,2,3)\n",
        "=IF(0,AVERAGE(C1:C1),4)\t=IF(1,8,SUM(B3:B3))\t=IF(1,5,Z99)\t=IF(C1,1,2)\t=IF(1<2<3,1,0)\t=IF(1,1/0,0)\n",
        "=if( 1+2*2 = A1 , IF(0,42,-3),0)+8\t=IF(-1,2,3)\t=IF(1,1,IF(0,1/0,C4))\t=IF(0,1,AA1)\t=IF(2<=1,1,0)\t=IF(F1,2,3)"
    ));
    for (address, expected) in [
        ("D1", "7"),
        ("E1", "8"),
        ("F1", "#CYCLE!"),
        ("A2", "6"),
        ("B2", "9"),
        ("C2", "#CYCLE!"),
        ("D2", "#ERROR!"),
        ("E2", "#ERROR!"),
        ("F2", "#ERROR!"),
        ("A3", "4"),
        ("B3", "8"),
        ("C3", "5"),
        ("D3", "#VALUE!"),
        ("E3", "#ERROR!"),
        ("F3", "#DIV/0!"),
        ("A4", "5"),
        ("B4", "2"),
        ("C4", "1"),
        ("D4", "#REF!"),
        ("E4", "0"),
        ("F4", "#CYCLE!"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{address}")).as_deref(),
            Some(expected),
            "{address}"
        );
    }
}

#[test]
fn seeded_groups_follow_later_rows_and_fill_across_fixed_ranges() {
    let original = include_str!("../../../../apps/sheet/Expenses.tsv").trim_end_matches('\n');
    let input = original.replace(
        "=COUNTIF($A$2:$A$6,D3)\t=SUMIF($A$2:$A$6,D3,$B$2:$B$6)",
        "\t",
    );
    let (mut app, rx) = open_with_wake(&input);
    click(&mut app, "E2");
    for key in ["ArrowRight", "ArrowDown"] {
        let shift = Held {
            shift: true,
            ..Held::default()
        };
        app.dispatch(Input::Stroke(key, shift, false), |f, _| Ok(f))
            .unwrap();
    }
    click(&mut app, "fill-down");
    settle(&mut app, &rx);
    let check = |app: &Display<Table>, travel, fare, food, meals| {
        for (address, expected) in [
            ("E2", travel),
            ("F2", fare),
            ("E3", food),
            ("F3", meals),
            ("E5", "5"),
            ("F5", "37.5"),
        ] {
            assert_eq!(
                app.host.text(&format!("value-{address}")).as_deref(),
                Some(expected),
                "{address}"
            );
        }
    };
    check(&app, "2", "20", "2", "11.5");
    assert_eq!(export(&mut app), original);
    click(&mut app, "A6");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "Food").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    check(&app, "1", "24", "3", "7.5");
    check(&open(&export(&mut app)), "1", "24", "3", "7.5");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    check(&app, "2", "20", "2", "11.5");
}

#[test]
fn seeded_groups_visit_only_matching_amounts_and_reject_bad_shapes() {
    let app = open(
        "Tea\t4\t=COUNTIF(A1:A3,\"tea\")\t=SUMIF(A1:A3,\"Tea\",B1:B3)\t=COUNTIF(B1:B1,4)\n\
         Rice\t=1/0\t=SUMIF(A1:A3,A2,B1:B3)\t=SUMIF(A1:A3,A1,B1:B2)\t=SUMIF(B1:B1,4)\n\
         TEA\ttip\t=IF(0,SUMIF(Z1:Z3,Z2),9)\t=COUNTIF(A1:A3,D3)\t=COUNTIF(A1:A3,\"T*\")\n\
         A \"B\"\t\t=COUNTIF(A1:A4,\"A \"\"B\"\"\")\t=COUNTIF(A1:A3,\"x)\t=COUNTIF(A1:A3,\"Milk\")",
    );
    for (address, expected) in [
        ("C1", "2"),
        ("D1", "4"),
        ("E1", "1"),
        ("C2", "#DIV/0!"),
        ("D2", "#REF!"),
        ("E2", "4"),
        ("C3", "9"),
        ("D3", "#CYCLE!"),
        ("E3", "#VALUE!"),
        ("C4", "1"),
        ("D4", "#ERROR!"),
        ("E4", "0"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{address}")).as_deref(),
            Some(expected),
            "{address}"
        );
    }
}

#[test]
fn seeded_groups_fill_keeps_quoted_addresses_and_includes_the_last_row() {
    let label = r#"Gate ""A"" B2"#;
    let formula = format!(r#"=SUMIF(A1:A$1024,"{label}",B1:B$1024)"#);
    let input = format!(
        "Gate \"A\" B2\t5\t{formula}\n{}Gate \"A\" B2\t8",
        "East\t1\n".repeat(1022)
    );
    let (mut app, rx) = open_with_wake(&input);
    click(&mut app, "C1");
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke("ArrowDown", shift, false), |f, _| Ok(f))
        .unwrap();
    click(&mut app, "fill-down");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-C1").as_deref(), Some("13"));
    assert_eq!(app.host.text("value-C2").as_deref(), Some("8"));
    assert_eq!(
        export(&mut app).lines().nth(1).unwrap(),
        format!("East\t1\t=SUMIF(A2:A$1024,\"{label}\",B2:B$1024)")
    );
}

#[test]
fn seeded_thresholds_include_the_boundary_and_average_only_numeric_amounts() {
    let app = open(
        "-2\t6\t=COUNTIF(A1:A5,\">=-2\")\t=SUMIF(A1:A5,\"<0\",B1:B5)\t=AVERAGEIF(A1:A5,\"<=0\",B1:B5)\n\
         0\t0\t=COUNTIF(A1:A5,\"<>0\")\t=SUMIF(A1:A5,\">.5\")\t=AVERAGEIF(A1:A5,\">=0\")\n\
         1\tlabel\t=COUNTIF(A1:A5,\"=1\")\t=COUNTIF(A1:A5,\"<>\")\t=AVERAGEIF(A1:A5,\">0\",B1:B5)\n\
         tea\t=Z1\t=COUNTIF(A1:A5,\"=>2\")\t=SUMIF(A1:A5,\"<= 1\",B1:B5)\t=AVERAGEIF(A1:A5,\"TEA\",B1:B5)\n\
         \t7\t=IF(0,AVERAGEIF(Z1:Z5,\"<3\"),8)\t=AVERAGEIF(A1:A5,\"\",B1:B5)\t=AVERAGEIF(A1:A5,1,B1:B2)",
    );
    for (address, expected) in [
        ("C1", "3"),
        ("D1", "6"),
        ("E1", "3"),
        ("C2", "2"),
        ("D2", "1"),
        ("E2", "0.5"),
        ("C3", "1"),
        ("D3", "#VALUE!"),
        ("E3", "#DIV/0!"),
        ("C4", "#VALUE!"),
        ("D4", "6"),
        ("E4", "#REF!"),
        ("C5", "8"),
        ("D5", "7"),
        ("E5", "#REF!"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{address}")).as_deref(),
            Some(expected),
            "{address}"
        );
    }
}

#[test]
fn seeded_thresholds_follow_later_edits_and_survive_fill_undo_and_export() {
    let original = include_str!("../../../../apps/sheet/Tables.tsv").trim_end();
    let input = original.replace("=ROUND(AVERAGEIF($B$2:$B$6,D3,$C$2:$C$6),2)", "");
    let (mut app, rx) = open_with_wake(&input);
    click(&mut app, "F2");
    app.dispatch(
        Input::Stroke(
            "ArrowDown",
            Held {
                shift: true,
                ..Held::default()
            },
            false,
        ),
        |f, _| Ok(f),
    )
    .unwrap();
    click(&mut app, "fill-down");
    settle(&mut app, &rx);
    let check = |app: &Display<Table>, expected: [&str; 6]| {
        for (address, expected) in ["E2", "F2", "E3", "F3", "E4", "F4"]
            .into_iter()
            .zip(expected)
        {
            assert_eq!(
                app.host.text(&format!("value-{address}")).as_deref(),
                Some(expected),
                "{address}"
            );
        }
    };
    let before = ["3", "22", "2", "84", "1", "108"];
    assert_eq!(app.host.text("value-F5").as_deref(), Some("60.67"));
    check(&app, before);
    assert_eq!(export(&mut app), original);
    click(&mut app, "B6");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "5").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    let after = ["2", "21", "3", "64", "2", "66"];
    assert_eq!(app.host.text("value-F5").as_deref(), Some("51.5"));
    check(&app, after);
    check(&open(&export(&mut app)), after);
    click(&mut app, "undo");
    settle(&mut app, &rx);
    check(&app, before);
    assert_eq!(export(&mut app), original);
}

#[test]
fn seeded_running_groups_reach_day_365_after_an_edit_and_undo() {
    let mut log = String::from("Day\tMode\tDistance\tTrips\tTotal\tMean\n");
    let formula = |name: &str, row, amounts: &str| format!("={name}(B$2:B{row},\"Bike\"{amounts})");
    for day in 1..=365 {
        let mode = if day % 2 == 1 { "Bike" } else { "Bus" };
        let row = day + 1;
        let amounts = format!(",C$2:C{row}");
        log.push_str(&format!(
            "{day}\t{mode}\t{day}\t{}\t{}\t{}\n",
            formula("COUNTIF", row, ""),
            formula("SUMIF", row, &amounts),
            formula("AVERAGEIF", row, &amounts)
        ));
    }
    let (mut app, rx) = open_with_wake(&log);
    let key = |app: &mut Display<Table>, name| {
        app.dispatch(Input::Stroke(name, Held::default(), false), |f, _| Ok(f))
            .unwrap();
    };
    let check = |app: &mut Display<Table>, total: &str, mean: &str| {
        key(app, "End");
        assert_eq!(app.host.text("value-D366").as_deref(), Some("183"));
        assert_eq!(app.host.text("value-E366").as_deref(), Some(total));
        assert_eq!(app.host.text("value-F366").as_deref(), Some(mean));
    };
    check(&mut app, "33489", "183");
    key(&mut app, "Home");
    click(&mut app, "C2");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "184").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    check(&mut app, "33672", "184");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    check(&mut app, "33489", "183");
}

#[test]
fn seeded_running_groups_require_the_same_test_and_aligned_sources() {
    let app = open(
        "2\t10\t100\t=COUNTIF(A1:A2,\">=2\")\t=SUMIF(A1:A2,\">=2\",B1:B2)\t=AVERAGEIF(A1:A2,\">2\",B1:B2)\n\
         3\t20\t200\t=COUNTIF(A1:A2,\"<=2\")\t=SUMIF(A1:A2,\">2\",C1:C2)\t=SUMIF(A1:A2,\">2\",C2:C3)\n\
         1\t30\t300\t=COUNTIF(A1:A2,\"<=3\")\t=SUMIF(A2:A3,\">2\",C2:C3)\t=SUMIF(A2:A3,\">=1\",C2:C3)\n\
         3\t=1/0\t400\t=COUNTIF(B1:B2,\"<=3\")\t=SUMIF(A1:A4,\">=1\",B1:B4)\t=SUMIF(A1:A3,\">=1\",B1:B3)",
    );
    for (row, expected) in [
        ["2", "30", "20"],
        ["1", "200", "300"],
        ["2", "200", "500"],
        ["0", "#DIV/0!", "60"],
    ]
    .into_iter()
    .enumerate()
    {
        for (column, value) in ["D", "E", "F"].into_iter().zip(expected) {
            let id = format!("value-{column}{}", row + 1);
            assert_eq!(app.host.text(&id).as_deref(), Some(value), "{id}");
        }
    }
}

#[test]
fn seeded_status_edit_updates_both_totals_and_survives_export() {
    let original = include_str!("../../../../apps/sheet/Invoices.tsv").trim_end_matches('\n');
    let (mut app, rx) = open_with_wake(original);
    let totals = |app: &Display<Table>, due, late| {
        assert_eq!(app.host.text("value-E6").as_deref(), Some(due));
        assert_eq!(app.host.text("value-F6").as_deref(), Some(late));
    };
    totals(&app, "500", "400");
    click(&mut app, "B3");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "Paid").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    totals(&app, "260", "160");
    totals(&open(&export(&mut app)), "260", "160");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    totals(&app, "500", "400");
    assert_eq!(export(&mut app), original);
}

#[test]
fn seeded_status_tests_select_amounts_without_reading_inactive_branches() {
    let app = open(concat!(
        " paid \t=IF($A1=\"PAID\",0,1/0)\t=IF(A1<>\"paid\",1,2)\t=IF(\"Paid\"=A1,3,4)\n",
        "A \"B\"\t=IF(A2=\"A \"\"B\"\"\",5,6)\t=IF(A3=\"\",7,8)\t=IF(A2=\"*\",9,10)\n",
        "\t=IF(A3<>\"\",11,12)\t=IF(0,IF(Z9=\"Yes\",1,0),13)\t=IF(1,14,IF(A1=\"no,1,2))\n",
        "12\t=IF(A4=\"12\",15,16)\t=IF(C4=\"Paid\",0,1)\t=IF(A1=\"Paid\",1/0,0)"
    ));
    for (cell, expected) in [
        ("B1", "0"),
        ("C1", "2"),
        ("D1", "3"),
        ("B2", "5"),
        ("C2", "7"),
        ("D2", "10"),
        ("B3", "12"),
        ("C3", "13"),
        ("D3", "#ERROR!"),
        ("B4", "16"),
        ("C4", "#CYCLE!"),
        ("D4", "#DIV/0!"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{cell}")).as_deref(),
            Some(expected),
            "{cell}"
        );
    }
}

#[test]
fn seeded_lookup_reprices_earlier_orders_undoes_and_reopens() {
    let source = include_str!("../../../../apps/sheet/Printshop.tsv").trim_end_matches('\n');
    let (mut app, rx) = open_with_wake(source);
    let check = |app: &Display<Table>, first, second, total| {
        assert_eq!(app.host.text("value-F2").as_deref(), Some(first));
        assert_eq!(app.host.text("value-F3").as_deref(), Some("20"));
        assert_eq!(app.host.text("value-F4").as_deref(), Some(second));
        assert_eq!(app.host.text("value-F6").as_deref(), Some(total));
    };
    check(&app, "36", "24", "104");
    click(&mut app, "B3");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "15").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    check(&app, "45", "30", "119");
    check(&open(&export(&mut app)), "45", "30", "119");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    check(&app, "36", "24", "104");
    assert_eq!(export(&mut app), source);
}

#[test]
fn seeded_lookup_reads_only_through_the_first_match_and_only_the_chosen_result() {
    let app = open(concat!(
        " Tea \t8\t=xlookup(\"tea\",A1:A4,B1:B4,1/0)\t=XLOOKUP(A1,$A$1:$B$1,A2:B2)\t=XLOOKUP(2,A5:A5,B4:B4,8)\n",
        "TEA\t=1/0\t=XLOOKUP(4,A1:A3,B1:B3)\t=XLOOKUP(\"4\",A1:A3,B1:B3,3+2)\t=XLOOKUP(2,A5:B6,A5:B6)\n",
        "4\t7\t=XLOOKUP(5,A1:A3,B1:B3)\t=XLOOKUP(4,A1:A3,B1:B2)\n",
        "=1/0\t\t=XLOOKUP(9,A1:A4,B1:B4,0)\t=XLOOKUP(A1,A1:A3,D4:D6)\n",
        "2\t3\t=XLOOKUP(9,A5:B5,A1:B1)\t=XLOOKUP(8,A1:B1,A5:B5)\n",
        "5\t6\t=IF(1,9,XLOOKUP(2,Z8:Z9,B1:B2))\t=XLOOKUP(5,A6:A6,B6:B6,0+)"
    ));
    for (cell, expected) in [
        ("C1", "8"),
        ("D1", "#VALUE!"),
        ("C2", "7"),
        ("D2", "5"),
        ("E1", "0"),
        ("E2", "#REF!"),
        ("C3", "#N/A"),
        ("D3", "#REF!"),
        ("C4", "#DIV/0!"),
        ("D4", "#CYCLE!"),
        ("C5", "#N/A"),
        ("D5", "3"),
        ("C6", "9"),
        ("D6", "#ERROR!"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{cell}")).as_deref(),
            Some(expected),
            "{cell}"
        );
    }
}

#[test]
fn seeded_lookup_reuses_a_catalog_and_refreshes_a_price_after_edit_and_undo() {
    let mut input = String::from("Product\tRate\tOrder\tQty\tPrice\tTotal");
    for n in 0..512 {
        let row = n + 2;
        input.push_str(&format!(
            "\nP{:03}\t{}\tP{:03}\t{}\t=XLOOKUP(C{row},$A$2:$A$513,$B$2:$B$513)\t=D{row}*E{row}",
            n + 1,
            n % 17 + 2,
            512 - n,
            n % 3 + 1
        ));
    }
    input.push_str("\nQuote\t\t\t\t\t=SUM(F2:F513)");
    let (mut app, rx) = open_with_wake(&input);
    let key = |app: &mut Display<Table>, name| {
        app.dispatch(Input::Stroke(name, Held::default(), false), |f, _| Ok(f))
            .unwrap();
    };
    let check = |app: &mut Display<Table>, rate, total| {
        key(app, "End");
        assert_eq!(app.host.text("value-E513").as_deref(), Some(rate));
        assert_eq!(app.host.text("value-F514").as_deref(), Some(total));
    };
    check(&mut app, "2", "10207");
    key(&mut app, "Home");
    click(&mut app, "B2");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "5").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    check(&mut app, "5", "10213");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    check(&mut app, "2", "10207");
}

#[test]
fn seeded_lookup_reuses_only_the_first_position_in_the_same_key_range() {
    let app = open(concat!(
        "A\t10\t1\t=XLOOKUP(\"B\",A1:A4,B1:B4)\t=XLOOKUP(\"a\",A1:A4,C1:C4)\n",
        "a\t20\t2\t=XLOOKUP(\"c\",A1:A4,B1:B4)\t=XLOOKUP(\"B\",A1:A4,C1:C4)\n",
        "B\t30\t3\t=XLOOKUP(\"A\",A2:A4,B2:B4)\t=XLOOKUP(\"B\",A2:A2,B2:B2,0)\n",
        "=1/0\t40\t4\t=XLOOKUP(1,C1:C4,B1:B4)\t=XLOOKUP(1,B1:B4,C1:C4)"
    ));
    for (cell, expected) in [
        ("D1", "30"),
        ("E1", "1"),
        ("D2", "#DIV/0!"),
        ("E2", "3"),
        ("D3", "20"),
        ("E3", "0"),
        ("D4", "10"),
        ("E4", "#N/A"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{cell}")).as_deref(),
            Some(expected),
            "{cell}"
        );
    }
}

#[test]
fn seeded_sales_report_updates_one_shop_and_reopens_with_both_filters() {
    let source = include_str!("../../../../apps/sheet/Sales.tsv").trim_end_matches('\n');
    let (mut app, rx) = open_with_wake(source);
    let check = |app: &Display<Table>, total, mean, paid, late| {
        for (cell, expected) in [
            ("E2", total),
            ("F2", mean),
            ("E3", "64"),
            ("F3", "32"),
            ("E6", paid),
            ("F6", late),
        ] {
            assert_eq!(
                app.host.text(&format!("value-{cell}")).as_deref(),
                Some(expected),
                "{cell}"
            );
        }
    };
    check(&app, "60", "30", "2", "1");
    click(&mut app, "B3");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "Paid").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    check(&app, "138", "46", "3", "0");
    check(&open(&export(&mut app)), "138", "46", "3", "0");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    check(&app, "60", "30", "2", "1");
}

#[test]
fn seeded_sales_filters_require_every_range_and_skip_unmatched_errors() {
    let app = open(concat!(
        "N\t2\t10\t=SUMIFS(C1:C4,A1:A4,\"N\",B1:B4,\">0\")\t=COUNTIFS(A1:A4,\"n\",B1:B4,\">0\")\n",
        "n\t0\t=1/0\t=SUMIFS(C1:C4,A1:A4,\"N\",B1:B4,0)\t=COUNTIFS(A1:A4,\"N\",B1:B4,0)\n",
        "S\t=1/0\t80\t=IF(0,SUMIFS(Z1:Z4,A1:A4,1),9)\t=AVERAGEIFS(C1:C4,A1:A4,\"none\")\n",
        "N\t3\t20\t=COUNTIFS(A1:A4,\"N\",B1:B3,0)\t=COUNTIFS(A1:A4,\"N\",B1:B4,\">0\",C1:C4,10)\n",
        "x\t1\t1\t=IF(1,9,COUNTIFS(A1:A4,\"N\",B1:B4))\t=COUNTIFS(A1:A4,\"N\",B1:B4,\"*\")"
    ));
    for (cell, expected) in [
        ("D1", "30"),
        ("E1", "2"),
        ("D2", "#DIV/0!"),
        ("E2", "1"),
        ("D3", "9"),
        ("E3", "#DIV/0!"),
        ("D4", "#REF!"),
        ("E4", "1"),
        ("D5", "#ERROR!"),
        ("E5", "#VALUE!"),
    ] {
        assert_eq!(
            app.host.text(&format!("value-{cell}")).as_deref(),
            Some(expected),
            "{cell}"
        );
    }
}

#[test]
fn seeded_sales_totals_extend_only_the_same_filters_within_the_read_limit() {
    let mut data = String::new();
    for row in 1..=512 {
        let paid = if row % 2 == 1 { "Yes" } else { "No" };
        data.push_str(&format!(
            "N\t{paid}\t2\t=SUMIFS(C$1:C{row},A$1:A{row},\"N\",B$1:B{row},\"Yes\")\n"
        ));
    }
    data.push_str("N\tNo\t5\t=SUMIFS(C$1:C513,A$1:A513,\"N\",B$1:B513,\"No\")");
    let mut app = open(&data);
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(app.host.text("value-D512").as_deref(), Some("512"));
    assert_eq!(app.host.text("value-D513").as_deref(), Some("517"));
}
