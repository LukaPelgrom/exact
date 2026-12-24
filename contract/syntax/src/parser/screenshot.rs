use super::*;

impl Parser<'_> {
    pub(super) fn screenshot_region(&mut self, span: Span, compare: bool) -> R<Step> {
        let target = self.str_lit("the screenshot target's testId")?;
        self.expect_word("at")?;
        let x = self.pixel("left offset", 0, u32::MAX)?;
        let y = self.pixel("top offset", 0, u32::MAX)?;
        self.expect_word("size")?;
        let width = self.pixel("width", 1, u32::MAX)?;
        let height = self.pixel("height", 1, u32::MAX)?;
        self.expect_word(if compare { "matches" } else { "as" })?;
        let name = self.ident()?.0;
        let within = if !compare {
            None
        } else if self.at_ident("within") {
            self.next();
            Some(self.pixel("tolerance", 0, 255)? as u8)
        } else {
            Some(0)
        };
        Ok(Step::ScreenshotRegion {
            target,
            rect: [x, y, width, height],
            name,
            within,
            span,
        })
    }

    fn pixel(&mut self, label: &str, min: u32, max: u32) -> R<u32> {
        if let TokenKind::Number(n) = *self.peek_kind() {
            if n.fract() == 0.0 && (min as f64..=max as f64).contains(&n) {
                self.next();
                return Ok(n as u32);
            }
        }
        self.err(
            "syntax-expected-step",
            format!("use a whole number from {min} to {max} for the screenshot {label}"),
        )
    }
}

pub(super) fn check(steps: &[Step]) -> R<()> {
    let mut saved = std::collections::BTreeMap::new();
    for step in steps {
        let Step::ScreenshotRegion {
            rect,
            name,
            within,
            span,
            ..
        } = step
        else {
            continue;
        };
        let size = &rect[2..];
        if within.is_none() {
            if let Some((_, first)) = saved.insert(name, (size, *span)) {
                return duplicate("screenshot", name, *span, first);
            }
        } else {
            let message = match saved.get(name) {
                Some((expected, _)) if *expected == size => continue,
                Some((expected, _)) => format!(
                    "match screenshot `{name}` with `size {} {}`",
                    expected[0], expected[1]
                ),
                None => format!("use `remember screenshot … as {name}` earlier in this test"),
            };
            return Err(SyntaxError {
                id: "syntax-expected-step",
                message,
                span: *span,
            });
        }
    }
    Ok(())
}
