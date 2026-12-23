use crate::{Input, Message, Targets};

impl Targets {
    pub(crate) fn command(&self, input: Input) -> Option<&'static str> {
        let &(letter, result) = self.picker?;
        let Input::Stroke(key, held, false) = input else {
            return None;
        };
        (held.control
            && !held.alt
            && !held.meta
            && !held.shift
            && letter.is_ascii_lowercase()
            && key.starts_with(letter)
            && key.len() == 1)
            .then_some(result)
    }
}

impl Message {
    /// Capture which results this input may return if it closes the picker.
    pub fn picker_acceptance(&self) -> impl Fn(&str) -> bool {
        let activation = matches!(
            self.input,
            Input::Up(..) | Input::MouseUp(..) | Input::Stroke("Enter" | " ", _, false)
        );
        #[cfg(feature = "button-access")]
        let activation = activation || self.button.as_ref().is_some_and(|button| button.invokes());
        let input = self.input;
        #[cfg(feature = "fields")]
        let input = match self.field {
            Some(crate::field::Event::Route(_, stroke)) => stroke,
            _ => input,
        };
        let command = self.window.command(input);
        move |key| !key.is_empty() && (activation || command == Some(key))
    }
}
