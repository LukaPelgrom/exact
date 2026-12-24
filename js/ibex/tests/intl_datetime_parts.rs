#![cfg(feature = "intl")]

use exact_js_api::{EngineConfig, JsEngine, StatelessGrants};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::compile_module;
use exact_js_intl_pack::{pack_base, PackFilter};
use exact_plan::Value;

#[test]
fn datetime_parts_preserve_local_fields_and_literals() {
    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US", "fr-FR", "ja-JP", "de-DE"]),
        calendars: Some(&["gregory"]),
    })
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default())
        .unwrap()
        .with_fixed_now_ms(86_400_000)
        .with_intl_postcard(&blob)
        .unwrap();
    let module = compile_module(
        "datetime.js",
        r#"
        function parts(locale, options, date) {
            const f = new Intl.DateTimeFormat(locale, options);
            const result = f.formatToParts(date);
            if (result.map(p => p.value).join("") !== f.format(date)) {
                throw Error("parts differ from format");
            }
            return result.map(p => p.type + ":" + p.value).join("|");
        }

        export function check() {
            const utc = { timeZone: "UTC", weekday: "short" };
            const west = "America/Los_Angeles";
            return [
                parts("en-US", utc, new Date(0)),
                parts("en-US", utc),
                parts("en-US", { timeZone: west, weekday: "long" }, 0),
                parts("fr-FR", { timeZone: "UTC", weekday: "narrow" }, 0),
                parts("en-US", { month: "narrow", timeZone: "UTC" }, 0),
                parts("en-US", { weekday: "short", month: "long", day: "numeric" }, 0),
                parts("ja-JP", { weekday: "long", year: "numeric", month: "short", day: "numeric" }, 0),
                parts("en-US", { timeZone: west, dateStyle: "medium" }, 0),
                parts("fr-FR", { timeZone: "UTC", dateStyle: "full" }, 0),
                parts("en-US", { timeZone: "UTC", weekday: "short",
                    year: "numeric", month: "short", day: "numeric" }, 0),
                parts("en-US", { timeZone: west,
                    year: "numeric", month: "2-digit", day: "2-digit" }, 0),
                parts("en-US", { timeZone: "UTC" }, { valueOf() { return 0; } }),
                parts("fr-FR", { timeStyle: "short" }, 0),
                parts("en-US", { dateStyle: "full", timeStyle: "long",
                    timeZone: "America/New_York" }, 0),
            ].join("\n");
        }

        export function offsetZones() {
            const long = (locale, timeZone) => parts(locale, { timeStyle: "long", timeZone }, 0);
            return [
                long("en-US", "Asia/Tokyo"),
                long("en-US", "Asia/Kolkata"),
                long("en-US", "Etc/GMT+5"),
                long("de-DE", "Asia/Tokyo"),
                long("en-US", "America/New_York"),
            ].join("\n");
        }

        export function timeStyles() {
            return [
                parts("en-US", { timeStyle: "short", timeZone: "UTC" }, 0),
                parts("en-US", { timeStyle: "medium", timeZone: "America/New_York" }, 0),
                parts("en-US", { dateStyle: "long", timeStyle: "short",
                    timeZone: "America/Los_Angeles" }, 0),
                parts("de-DE", { timeStyle: "short", timeZone: "Europe/Berlin" }, 0),
                parts("en-US", { timeStyle: "long" }, 0),
            ].join("\n");
        }

        export function errors() {
            const f = new Intl.DateTimeFormat("en-US", { timeZone: "UTC" });
            return [
                () => f.formatToParts(new Date(NaN)),
                () => f.formatToParts(Infinity),
                () => new Intl.DateTimeFormat("en-US", { weekday: "medium" }),
                () => new Intl.DateTimeFormat("en-US", { dateStyle: "full", weekday: "short" }),
            ].map(fn => {
                try { fn(); return "ok"; } catch (e) { return e.name; }
            }).join("|");
        }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CLOCK);
    let mut call = |name| {
        let out = engine.call_stateless(&module, name, &[], None).unwrap();
        Value::from_bytes(&out.value_bytes)
            .unwrap()
            .text()
            .to_owned()
    };
    assert_eq!(
        call("check"),
        [
            "weekday:Thu",
            "weekday:Fri",
            "weekday:Wednesday",
            "weekday:J",
            "month:J",
            "weekday:Thu|literal:, |month:January|literal: |day:1",
            "year:1970|literal:年|month:1|literal:月|day:1|literal:日|weekday:木曜日",
            "month:Dec|literal: |day:31|literal:, |year:1969",
            "weekday:jeudi|literal: |day:1|literal: |month:janvier|literal: |year:1970",
            "weekday:Thu|literal:, |month:Jan|literal: |day:1|literal:, |year:1970",
            "month:12|literal:/|day:31|literal:/|year:1969",
            "month:1|literal:/|day:1|literal:/|year:1970",
            "hour:00|literal::|minute:00",
            concat!(
                "weekday:Wednesday|literal:, |month:December|literal: |day:31|literal:, |",
                "year:1969|literal: at |hour:7|literal::|minute:00|literal::|second:00|",
                "literal:\u{202f}|dayPeriod:PM|literal: |timeZoneName:EST"
            ),
        ]
        .join("\n")
    );
    // Node 24 uses a narrow no-break space before the day period.
    let am = "literal:\u{202f}|dayPeriod:AM";
    let pm = "literal:\u{202f}|dayPeriod:PM";
    assert_eq!(
        call("offsetZones"),
        [
            format!("hour:9|literal::|minute:00|literal::|second:00|{am}|literal: |timeZoneName:GMT+9"),
            format!("hour:5|literal::|minute:30|literal::|second:00|{am}|literal: |timeZoneName:GMT+5:30"),
            format!("hour:7|literal::|minute:00|literal::|second:00|{pm}|literal: |timeZoneName:GMT-5"),
            "hour:09|literal::|minute:00|literal::|second:00|literal: |timeZoneName:GMT+9".to_owned(),
            format!("hour:7|literal::|minute:00|literal::|second:00|{pm}|literal: |timeZoneName:EST"),
        ]
        .join("\n")
    );
    assert_eq!(
        call("timeStyles"),
        [
            format!("hour:12|literal::|minute:00|{am}"),
            format!("hour:7|literal::|minute:00|literal::|second:00|{pm}"),
            format!("month:December|literal: |day:31|literal:, |year:1969|literal: at |hour:4|literal::|minute:00|{pm}"),
            "hour:01|literal::|minute:00".to_owned(),
            format!("hour:12|literal::|minute:00|literal::|second:00|{am}|literal: |timeZoneName:UTC"),
        ]
        .join("\n")
    );
    assert_eq!(call("errors"), "RangeError|RangeError|RangeError|TypeError");
}
