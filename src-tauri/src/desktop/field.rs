//! The text box being typed into, read back through Windows UI Automation (as `screen`
//! does), to see which words the user corrects (`pipeline::watch`, an opt-in setting).
//!
//! Only the focused box is read, or the nearest element around it that shows the typed text
//! (up to four: some editors keep the focus in a small box of their own). Password boxes
//! never. Nothing read is stored or logged.

use super::input::Target;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const LEVELS: usize = 4;
/// Characters read at most.
const MAX_CHARS: i32 = 50_000;

/// What a look at the text box gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    Text(String),
    /// The focus is elsewhere, or the box does not answer.
    Gone,
}

#[derive(Clone, Copy)]
enum Way {
    Value,
    Text,
}

/// Leaves COM when dropped: declared last in `Field`, after everything that uses it.
struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// Used on the thread that made it.
pub struct Field {
    /// The focused box, and the element and the way that showed the typed text.
    found: Option<(IUIAutomationElement, IUIAutomationElement, Way)>,
    automation: IUIAutomation,
    window: usize,
    _com: Com,
}

impl Field {
    pub fn of(target: Target) -> Option<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let com = Com;
            Some(Self {
                found: None,
                automation: CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?,
                window: target.foreground_handle(),
                _com: com,
            })
        }
    }

    /// The focused box's text once it `holds` what was typed; from then on, that box only.
    pub fn look(&mut self, holds: &dyn Fn(&str) -> bool) -> Option<Look> {
        unsafe {
            if GetForegroundWindow() as usize != self.window {
                return Some(Look::Gone);
            }
            let focused = self.automation.GetFocusedElement().ok();
            if let Some((held, element, way)) = &self.found {
                let same = focused.is_some_and(|focused| {
                    self.automation
                        .CompareElements(held, &focused)
                        .is_ok_and(|same| same.as_bool())
                });
                let text = same.then(|| read(element, *way)).flatten();
                return Some(text.map_or(Look::Gone, Look::Text));
            }
            let focused = focused?;
            let walker = self.automation.ControlViewWalker().ok()?;
            let mut element = focused.clone();
            for level in 0..=LEVELS {
                for way in [Way::Value, Way::Text] {
                    if let Some(text) = read(&element, way).filter(|text| holds(text)) {
                        self.found = Some((focused, element, way));
                        return Some(Look::Text(text));
                    }
                }
                if level < LEVELS {
                    element = walker.GetParentElement(&element).ok()?;
                }
            }
            None
        }
    }
}

unsafe fn read(element: &IUIAutomationElement, way: Way) -> Option<String> {
    // Unknown counts as a password, as in `screen`.
    if element.CurrentIsPassword().map_or(true, |is| is.as_bool()) {
        return None;
    }
    let text = match way {
        Way::Value => element
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()?
            .CurrentValue(),
        Way::Text => element
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .ok()?
            .DocumentRange()
            .and_then(|range| range.GetText(MAX_CHARS)),
    };
    Some(text.ok()?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the box that has the focus now, whatever it is; says only how much it holds.
    /// `cargo test reads_the_focused_box -- --ignored --nocapture`
    #[test]
    #[ignore = "reads the text box in use"]
    fn reads_the_focused_box() {
        let target = super::super::input::capture_target().expect("a window with the focus");
        let mut field = Field::of(target).expect("UI Automation");
        for _ in 0..3 {
            let started = std::time::Instant::now();
            let told = match field.look(&|_| true) {
                Some(Look::Text(text)) => format!("{} characters", text.chars().count()),
                Some(Look::Gone) => "gone".into(),
                None => "nothing to read".into(),
            };
            println!("{told}, {} ms", started.elapsed().as_millis());
        }
    }
}
