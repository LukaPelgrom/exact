// Shared privately by the two layout drivers and the session and engine wrappers.
macro_rules! forward_methods {
    (layout $wrapper:ident) => {
        forward_methods! { $wrapper;
            fn settle(&mut self);
            fn begin(&mut self);
            fn commit(&mut self) -> bool;
            fn rollback(&mut self) -> Option<u64>;
            fn unmount(&mut self, id: SlotId) -> Result<bool, CoreFault>;
            fn place_before(&mut self, id: SlotId, parent: SlotId, before: Option<SlotId>) -> Result<(), CoreFault>;
            fn set_text(&mut self, id: SlotId, text: &str) -> Result<bool, CoreFault>;
            fn set_root_font(&mut self, body: BodyFont) -> Result<bool, CoreFault>;
            fn set_text_source(&mut self, source: &TextSource);
        }
    };
    ($wrapper:ident; $(
        $(#[$attr:meta])*
        $vis:vis fn $method:ident(&$($receiver:ident)+ $(, $arg:ident: $ty:ty)* $(,)?) $(-> $ret:ty)?;
    )*) => {
        $(
            $(#[$attr])*
            $vis fn $method(&$($receiver)+ $(, $arg: $ty)*) $(-> $ret)? {
                forward_methods!(@target $wrapper $($receiver)+).$method($($arg),*)
            }
        )*
    };
    (@target $wrapper:ident mut $this:ident) => { forward_methods!(@target $wrapper $this) };
    (@target TerminalLayoutDriver $this:ident) => { $this.0 };
    (@target MeasuredDriver $this:ident) => { $this.inner };
    (@target Session $this:ident) => { $this.core };
    (@target CoreDrawing $this:ident) => { $this.core };
    (@target Lifecycle $this:ident) => { $this.engine };
    (@target Collecting $this:ident) => { $this.engine };
}
