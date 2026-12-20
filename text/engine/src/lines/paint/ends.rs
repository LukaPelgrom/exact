//! Where a line's content, its trailing white space and its last places
//! end, found a cell a paint step.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

/// The walks back from a line's end that find where its content, its
/// trailing white space and its last places end.
#[derive(Clone, Copy)]
pub(super) enum Ends {
    /// Over the places that end the line's content, having passed one.
    Content { stepped: bool },
    /// Over the white space the line keeps and the places among it.
    Places,
    /// Over empty inlines and places after a soft hyphen at the line end.
    Hyphen { last: usize },
}

impl PaintJob {
    /// One cell of the walks that find where the line's content, its
    /// trailing white space and its last places end; false once they have
    /// ended, having read none. An out-of-flow box's place is no content of
    /// its line: white space that would trail without it trails before it
    /// (CSS Text 3 §4.1.3). The place stays on the line only where that
    /// space fits, so the measure counts the space and the painted line
    /// does not. A paragraph without empty or positioned inlines needs no backward walk.
    pub(super) fn find_ends(&mut self, p: PreparedRef<'_>) -> bool {
        let cells = &p.flow.cells;
        let placed = p.flow.has_place;
        loop {
            #[cfg(test)]
            let whole = self.whole_walk;
            #[cfg(not(test))]
            let whole: Option<usize> = None;
            match self.ends {
                None => return false,
                // The line's content ends before the last run of trailing
                // white space and places, however they alternate.
                Some(Ends::Content { stepped }) => {
                    let read = placed && self.fit_end > self.first;
                    let place = read && cells[self.fit_end - 1].is_place();
                    #[cfg(test)]
                    {
                        self.end_reads[0] += usize::from(read);
                    }
                    if place {
                        self.fit_end -= 1;
                        self.ends = Some(Ends::Content { stepped: true });
                    } else if stepped {
                        // Past a place, white space before it trails too.
                        let trimmed = p.trim_end_at(self.fit_end).max(self.first);
                        self.space |= trimmed < self.fit_end;
                        self.fit_end = trimmed;
                        self.ends = Some(Ends::Content { stepped: false });
                    } else {
                        // White space the line keeps is still its trailing
                        // white space when the line is reordered (UAX #9
                        // L1), and a place among it does not end it.
                        self.places = self.fit_end;
                        self.ends = Some(Ends::Places);
                    }
                    if read && whole != Some(0) {
                        return true;
                    }
                }
                Some(Ends::Places) => {
                    let read = placed && self.places > self.first;
                    let trails = read && {
                        let c = cells[self.places - 1];
                        c.is_place() || matches!(c.ch(), ' ' | '\t')
                    };
                    #[cfg(test)]
                    {
                        self.end_reads[1] += usize::from(read);
                    }
                    if trails {
                        self.places -= 1;
                    } else {
                        self.ends = Some(Ends::Hyphen { last: self.end });
                    }
                    if read && whole != Some(1) {
                        return true;
                    }
                }
                // A soft hyphen taken at the line's end shows its hyphen
                // past trailing paint positions, which have no text.
                Some(Ends::Hyphen { last }) => {
                    let ends_paragraph = self.b.byte() >= p.flow.text.len();
                    let read = !ends_paragraph
                        && p.flow.has_paint_positions
                        && p.settings.applies(PlaceRule::SoftHyphen)
                        && last > self.start;
                    #[cfg(test)]
                    {
                        self.end_reads[2] += usize::from(read);
                    }
                    if read && cells[last - 1].is_outside_line_breaking() {
                        self.ends = Some(Ends::Hyphen { last: last - 1 });
                    } else {
                        if !ends_paragraph && last > self.start && cells[last - 1].ch() == '\u{ad}'
                        {
                            self.hyphen_end = Some(p.flow.byte(last));
                        }
                        self.found_ends(p);
                    }
                    if read && whole != Some(2) {
                        return true;
                    }
                }
            }
        }
    }

    /// The line's ends are found: the places that end it keep their
    /// positions in its content where no white space stands before them
    /// and no hyphen is drawn there, so an inline box around one has a
    /// piece there.
    fn found_ends(&mut self, p: PreparedRef<'_>) {
        self.ends = None;
        if !self.space && self.hyphen_end.is_none() {
            self.fit_end = p.trim_end_at(self.end).max(self.first);
        }
        let leading_and_trailing = p.styles[0].white_space == WhiteSpace::BreakSpaces
            && self.fit_end > self.first
            && p.flow.cells[self.first].ch() == ' '
            && p.flow.cells[self.fit_end - 1].ch() == ' ';
        self.skipped_space = if p.base_at(self.start) == 1 && !leading_and_trailing {
            self.first
        } else {
            self.fit_end.saturating_sub(1)
        };
    }
}

#[cfg(test)]
#[path = "ends_tests.rs"]
mod tests;
