//! The text of a whole page or document: also what is scrolled out of sight, and what a mail
//! page keeps folded.

use std::time::{Duration, Instant};

use toca_core::{Error, Result};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    ES_READONLY, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_GETTEXT, WM_GETTEXTLENGTH,
};
use windows::core::BSTR;

use super::{PAGES_BUDGET, UiaTree, string_prop};

/// Longest one question to the page may take.
const PATIENCE_MS: u32 = 4_000;
/// How often the page is searched for more to unfold, and how long it gets to do so.
const ROUNDS: usize = 5;
const UNFOLD_TIME: Duration = Duration::from_millis(450);
/// Asks an old text field which letters are selected.
const EM_GETSEL: u32 = 0x00B0;
/// Longest a look for names may take.
const NAMES_BUDGET: Duration = Duration::from_millis(500);

/// The same for tables and columns, of which a database may have many.
const TABLES_BUDGET_MS: u32 = 1_500;
/// What code editors made with web pages call the place at the foot of their window that says
/// where the caret is: `Ln 3, Col 14 (8 selected)`.
const CARET_PLACE: &str = "status.editor.selection";

/// Buttons that show more of a mail conversation and do nothing else.
const UNFOLDS: &[&str] = &[
    "expand all",
    "expand conversation",
    "expand all messages",
    "show all messages",
    "show message history",
    "show more messages",
    "see more messages",
    "load more messages",
    "show quoted text",
    "show trimmed content",
    "alle maximieren",
    "gekürzten inhalt anzeigen",
    "tout développer",
    "afficher le contenu abrégé",
    "expandir todo",
    "mostrar contenido reducido",
    "rozwiń wszystko",
    "pokaż przyciętą treść",
];

/// `Expand all (Ctrl+;)`, or `6 older messages`.
fn unfolds(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    let mut words = name.split_whitespace();
    let counted = words.next().is_some_and(|w| w.parse::<u16>().is_ok())
        && matches!(
            words.next(),
            Some("older" | "earlier" | "previous" | "more")
        )
        && words.next().is_some_and(|w| w.starts_with("message"));
    counted
        || UNFOLDS.iter().any(|u| {
            name.strip_prefix(u)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(" ("))
        })
}

/// Text that the person has selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    pub text: String,
    /// Typing would replace it.
    pub editable: bool,
}

/// Where the next letter goes in a text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caret {
    /// Some of the text is selected, and typing would replace it.
    pub selects: bool,
    /// As far as can be told, something else than a space stands right before it.
    pub tight: bool,
}

/// What a page says.
#[derive(Debug, Clone, Default)]
pub struct PageText {
    /// The page's address, for a page in a browser.
    pub url: String,
    pub text: String,
    /// Longer than asked for: the end is missing.
    pub cut: bool,
}

/// Up to `most` letters of a part of a text. SSMS makes something up when there are none.
fn letters(range: &IUIAutomationTextRange, most: usize) -> Option<String> {
    let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
    // SAFETY: read-only queries on a range of a live element.
    unsafe {
        if range.CompareEndpoints(start, range, end).ok()? == 0 {
            return Some(String::new());
        }
        Some(range.GetText(most as i32).ok()?.display().to_string())
    }
}

/// The caret from what the foot of an editor says about it. Its words are in any language.
fn caret_from(place: &str) -> Caret {
    let mut numbers = place
        .split(|c: char| !c.is_ascii_digit())
        .filter(|n| !n.is_empty());
    let column = numbers.nth(1);
    Caret {
        selects: place.contains('('),
        tight: column != Some("1"),
    }
}

/// The whole text of one document, up to `most` characters.
fn text_of(e: &IUIAutomationElement, most: usize) -> Option<String> {
    // SAFETY: read-only queries on a live element of another program.
    let text = unsafe {
        e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .ok()?
            .DocumentRange()
            .ok()?
            .GetText(most as i32)
            .ok()?
    };
    // Pictures and boxes stand in the text as one letter without a shape. Word and others end
    // a paragraph with a lone carriage return.
    let text = text.display().to_string().replace(['\u{FFFC}', '\r'], "\n");
    let text = toca_core::strip_format_chars(&text);
    let mut out = String::with_capacity(text.len());
    let mut blank = true;
    for line in text.lines().map(str::trim) {
        if line.is_empty() && blank {
            continue;
        }
        blank = line.is_empty();
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

/// What is selected in a text field of an older program: it does not tell a screen reader, but
/// it answers when it is asked the old way.
fn selected_in_field(e: &IUIAutomationElement, most: usize) -> Option<Selected> {
    // SAFETY: read-only questions to a live window, each with a limit in time. The text goes into
    // a local that is as long as the message says.
    unsafe {
        let h = e.CurrentNativeWindowHandle().ok()?;
        let mut class = [0u16; 128];
        let n = GetClassNameW(h, &mut class).max(0) as usize;
        if !String::from_utf16_lossy(&class[..n])
            .to_lowercase()
            .contains("edit")
        {
            return None;
        }
        let ask = |what, w: usize, l: isize| {
            let mut answer = 0usize;
            let (w, l) = (WPARAM(w), LPARAM(l));
            let sent = SendMessageTimeoutW(h, what, w, l, SMTO_ABORTIFHUNG, 500, Some(&mut answer));
            (sent.0 != 0).then_some(answer)
        };
        // Both ends come in one number, so they are right only in the first 65,535 letters.
        let ends = ask(EM_GETSEL, 0, 0)?;
        let (from, to) = (ends & 0xFFFF, (ends >> 16) & 0xFFFF);
        let long = ask(WM_GETTEXTLENGTH, 0, 0)?;
        if from >= to || to > long || long >= 0xFFFF || to - from > most {
            return None;
        }
        let mut all = vec![0u16; long + 1];
        let got = ask(WM_GETTEXT, all.len(), all.as_mut_ptr() as isize)?;
        let text = String::from_utf16_lossy(all[..got.min(long)].get(from..to)?);
        Some(Selected {
            text: text.replace("\r\n", "\n"),
            editable: GetWindowLongW(h, GWL_STYLE) & ES_READONLY == 0,
        })
        .filter(|s| !s.text.trim().is_empty())
    }
}

impl UiaTree {
    /// The pages and documents in a window: the first of each branch, never what is inside one.
    pub(super) fn documents(
        &self,
        window: HWND,
    ) -> windows::core::Result<Vec<IUIAutomationElement>> {
        let t = Instant::now();
        let mut found = Vec::new();
        // SAFETY: read-only queries on a window of another program; the condition, the request
        // and the elements are ours to release.
        unsafe {
            let request = self.auto.CreateCacheRequest()?;
            request.AddProperty(UIA_ControlTypePropertyId)?;
            request.AddProperty(UIA_ValueValuePropertyId)?;
            request.AddProperty(UIA_BoundingRectanglePropertyId)?;
            let all = self.auto.ControlViewCondition()?;
            let mut level = vec![self.auto.ElementFromHandle(window)?];
            while !level.is_empty() && t.elapsed() < PAGES_BUDGET {
                let mut next = Vec::new();
                for e in &level {
                    let Ok(inside) = e.FindAllBuildCache(TreeScope_Children, &all, &request) else {
                        continue;
                    };
                    for i in 0..inside.Length().unwrap_or(0) {
                        let Ok(e) = inside.GetElement(i) else {
                            continue;
                        };
                        if e.CachedControlType() == Ok(UIA_DocumentControlTypeId) {
                            found.push(e);
                        } else {
                            next.push(e);
                        }
                    }
                }
                level = next;
            }
        }
        Ok(found)
    }

    /// What has the keyboard hides what is typed into it.
    pub fn in_password(&self) -> bool {
        self.probe_timeout();
        // SAFETY: read-only queries on the element with the keyboard.
        unsafe {
            self.auto
                .GetFocusedElement()
                .and_then(|e| e.CurrentIsPassword())
                .is_ok_and(|b| b.as_bool())
        }
    }

    /// The text that is selected where the keyboard is, up to `most` characters.
    pub fn selection(&self, most: usize) -> Option<Selected> {
        self.probe_timeout();
        // SAFETY: read-only queries on the element with the keyboard and its text.
        unsafe {
            let e = self.auto.GetFocusedElement().ok()?;
            if e.CurrentProcessId().ok()? as u32 == self.own_pid
                || e.CurrentIsPassword().is_ok_and(|b| b.as_bool())
            {
                return None;
            }
            let Ok(writing) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            else {
                return selected_in_field(&e, most);
            };
            let ranges = writing.GetSelection().ok()?;
            // Several at once (columns, every other word) cannot be replaced by one text.
            if ranges.Length().ok()? != 1 {
                return None;
            }
            let range = ranges.GetElement(0).ok()?;
            let text = range.GetText(most as i32 + 1).ok()?.display().to_string();
            if text.trim().is_empty() || text.chars().count() > most {
                return None;
            }
            let read_only = range
                .GetAttributeValue(UIA_IsReadOnlyAttributeId)
                .ok()
                .and_then(|v| bool::try_from(&v).ok())
                .or_else(|| {
                    e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .ok()?
                        .CurrentIsReadOnly()
                        .ok()
                        .map(|b| b.as_bool())
                });
            let writes = e.CurrentControlType() == Ok(UIA_EditControlTypeId);
            Some(Selected {
                // Word and others end a paragraph with a lone carriage return.
                text: text.replace("\r\n", "\n").replace('\r', "\n"),
                editable: !read_only.unwrap_or(!writes),
            })
        }
    }

    /// The text that has the keyboard, and what of it is selected: nothing long where only the
    /// caret stands. Not in a field that hides what is typed.
    fn writing(&self) -> Option<(IUIAutomationTextRange, IUIAutomationTextRange)> {
        // SAFETY: read-only queries on the element with the keyboard and its text.
        unsafe {
            let e = self.auto.GetFocusedElement().ok()?;
            if e.CurrentIsPassword().is_ok_and(|p| p.as_bool()) {
                return None;
            }
            let text = e
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?;
            let selected = text.GetSelection().ok()?.GetElement(0).ok()?;
            Some((text.DocumentRange().ok()?, selected))
        }
    }

    /// Where the next letter goes in the text that has the keyboard.
    pub fn caret(&self) -> Option<Caret> {
        self.probe_timeout();
        let (_, range) = self.writing()?;
        let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
        // SAFETY: reads a part of the text; only our own copy of the range moves.
        unsafe {
            // Before its end: that is where it goes on when nothing is selected any more.
            let before = range.Clone().ok()?;
            before.MoveEndpointByRange(start, &range, end).ok()?;
            before
                .MoveEndpointByUnit(start, TextUnit_Character, -1)
                .ok()?;
            let letter = letters(&before, 2)?;
            Some(Caret {
                selects: range.CompareEndpoints(start, &range, end).ok()? != 0,
                tight: letter
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_whitespace() && c != '('),
            })
        }
    }

    /// The same for a code editor made with web pages: the foot of its window says it.
    pub fn caret_at_foot(&self) -> Option<Caret> {
        self.probe_timeout();
        // SAFETY: a read-only query for one element of the window in front.
        let place = unsafe {
            let id = VARIANT::from(BSTR::from(CARET_PLACE));
            let what = self
                .auto
                .CreatePropertyCondition(UIA_AutomationIdPropertyId, &id)
                .ok()?;
            let window = self.auto.ElementFromHandle(GetForegroundWindow()).ok()?;
            window
                .FindFirst(TreeScope_Descendants, &what)
                .ok()?
                .CurrentName()
                .ok()?
        };
        Some(caret_from(&place.display().to_string()))
    }

    /// The marks (automation ids) of what the element with the keyboard lies in, from the
    /// inside out. Programs give them to the parts of their windows.
    pub fn around_focus(&self) -> Vec<String> {
        const DEEP: usize = 40;
        self.probe_timeout();
        let mut all = Vec::new();
        // SAFETY: read-only queries, each on an element that the one before gave us.
        unsafe {
            let (Ok(walker), Ok(request), Ok(mut at)) = (
                self.auto.ControlViewWalker(),
                self.auto.CreateCacheRequest(),
                self.auto.GetFocusedElement(),
            ) else {
                return all;
            };
            let _ = request.AddProperty(UIA_AutomationIdPropertyId);
            for _ in 0..DEEP {
                let Ok(up) = walker.GetParentElementBuildCache(&at, &request) else {
                    break;
                };
                all.extend(string_prop(&up, UIA_AutomationIdPropertyId));
                at = up;
            }
        }
        all.retain(|id| !id.is_empty());
        all
    }

    /// For a query: what stands in the trees and over the columns of the window in front, and
    /// the text that has the keyboard, up to `most` letters, with how many of them stand before
    /// the caret. No row of a result is read. `counts` says by what stands in a tree whether it
    /// is one with tables; without it all are.
    pub fn tables(
        &self,
        most: usize,
        counts: Option<fn(&[String]) -> bool>,
    ) -> (Vec<String>, Option<(String, usize)>) {
        self.wait_at_most(TABLES_BUDGET_MS);
        // SAFETY: read-only queries; the conditions, the request and the elements are ours to
        // release.
        unsafe {
            let names = || -> windows::core::Result<Vec<String>> {
                let request = self.auto.CreateCacheRequest()?;
                request.AddProperty(UIA_NamePropertyId)?;
                request.AddProperty(UIA_LevelPropertyId)?;
                request.AddProperty(UIA_ControlTypePropertyId)?;
                let with = |property, value| self.auto.CreatePropertyCondition(property, &value);
                let kind =
                    |id: UIA_CONTROLTYPE_ID| with(UIA_ControlTypePropertyId, VARIANT::from(id.0));
                let seen = with(UIA_IsOffscreenPropertyId, VARIANT::from(false))?;
                // What is seen in `at` of a kind, and the heads of columns.
                let find = |at: &IUIAutomationElement, id| -> windows::core::Result<Vec<_>> {
                    let head = kind(UIA_HeaderItemControlTypeId)?;
                    let either = self.auto.CreateOrCondition(&kind(id)?, &head)?;
                    let what = self.auto.CreateAndCondition(&either, &seen)?;
                    let all = at.FindAllBuildCache(TreeScope_Descendants, &what, &request)?;
                    Ok((0..all.Length()?)
                        .filter_map(|i| all.GetElement(i).ok())
                        .collect())
                };
                let name = |e: &IUIAutomationElement| {
                    let level = e.GetCachedPropertyValue(UIA_LevelPropertyId).ok()?;
                    // The top of such a tree is a server, and who is signed in there.
                    let top = i32::try_from(&level).is_ok_and(|l| l == 1);
                    string_prop(e, UIA_NamePropertyId).filter(|_| !top)
                };
                let items = |at: &IUIAutomationElement| -> windows::core::Result<Vec<String>> {
                    let found = find(at, UIA_TreeItemControlTypeId)?;
                    Ok(found.iter().filter_map(name).collect())
                };
                let window = self.auto.ElementFromHandle(GetForegroundWindow())?;
                let Some(counts) = counts else {
                    return items(&window);
                };
                let mut all = Vec::new();
                for e in find(&window, UIA_TreeControlTypeId)? {
                    if e.CachedControlType()? == UIA_TreeControlTypeId {
                        all.extend(Some(items(&e)?).filter(|i| counts(i)).unwrap_or_default());
                    } else {
                        all.extend(name(&e));
                    }
                }
                Ok(all)
            };
            let text = || {
                let (all, caret) = self.writing()?;
                let before = all.Clone().ok()?;
                let end = TextPatternRangeEndpoint_End;
                before.MoveEndpointByRange(end, &caret, end).ok()?;
                let count = letters(&before, most)?.chars().count();
                let all = letters(&all, most)?;
                // An editor made with web pages gives no text, only its own label or some of it.
                let label = self.auto.GetFocusedElement().ok()?.CurrentName().ok()?;
                let label = label.display().to_string();
                (!label.trim().starts_with(all.trim())).then_some((all, count))
            };
            (names().unwrap_or_default(), text())
        }
    }

    /// What the window in front says, for names in it: its controls, and about `most` letters
    /// of its page or document.
    pub fn front_words(&mut self, most: usize) -> Vec<String> {
        // SAFETY: a read-only query.
        let window = unsafe { GetForegroundWindow() };
        let mut found: Vec<String> = self
            .snapshot_window(window.0 as isize, NAMES_BUDGET)
            .map(|s| {
                let words = s.elements.into_iter().flat_map(|e| [Some(e.name), e.value]);
                words.flatten().chain([s.title]).collect()
            })
            .unwrap_or_default();
        self.probe_timeout();
        if let Some(text) = self
            .biggest_document(window)
            .and_then(|page| text_of(&page, most))
        {
            found.push(text);
        }
        found
    }

    /// The address of the page in front, if a browser is.
    pub fn front_page(&self) -> Option<String> {
        // SAFETY: a read-only query.
        let page = self.biggest_document(unsafe { GetForegroundWindow() })?;
        string_prop(&page, UIA_ValueValuePropertyId).filter(|u| !u.trim().is_empty())
    }

    fn biggest_document(&self, window: HWND) -> Option<IUIAutomationElement> {
        self.documents(window).ok()?.into_iter().max_by_key(|e| {
            // SAFETY: reads a cached property.
            let r = unsafe { e.CachedBoundingRectangle() }.unwrap_or_default();
            i64::from(r.right - r.left) * i64::from(r.bottom - r.top)
        })
    }

    /// Reads the page or document in front, up to `most` characters. With `unfold`, first
    /// presses the buttons that show the rest of a mail conversation.
    pub fn read_page(&mut self, unfold: bool, most: usize) -> Result<PageText> {
        self.wait_at_most(PATIENCE_MS);
        // SAFETY: a read-only query.
        let window = unsafe { GetForegroundWindow() };
        let nothing = || Error::Other("there is no page or document in front to read".into());
        let mut page = self.biggest_document(window).ok_or_else(nothing)?;
        // SAFETY: a read-only query.
        if unsafe { page.CurrentProcessId() }.is_ok_and(|p| p as u32 == self.own_pid) {
            return Err(nothing());
        }
        if unfold && self.unfold(&page).unwrap_or(false) {
            // The page may have been built anew.
            page = self.biggest_document(window).unwrap_or(page);
        }
        let url = string_prop(&page, UIA_ValueValuePropertyId).unwrap_or_default();
        // One more than wanted tells whether something is missing.
        let mut text = text_of(&page, most + 1).unwrap_or_default();
        for inner in self.inner_pages(&page).unwrap_or_default() {
            let room = most.saturating_sub(text.chars().count());
            let Some(more) = text_of(&inner, room + 1).filter(|_| room > 0) else {
                continue;
            };
            let start: String = more.trim().chars().take(80).collect();
            if !start.is_empty() && !text.contains(&start) {
                text.push('\n');
                text.push_str(&more);
            }
        }
        if text.trim().is_empty() {
            return Err(Error::Other(
                "the page in front does not say what it shows: use the screenshot".into(),
            ));
        }
        let cut = text.chars().count() > most;
        if cut {
            text = text.chars().take(most).collect();
        }
        Ok(PageText { url, text, cut })
    }

    /// Pages inside the page: mail sites often show each mail in one.
    fn inner_pages(
        &self,
        page: &IUIAutomationElement,
    ) -> windows::core::Result<Vec<IUIAutomationElement>> {
        // SAFETY: read-only queries on a live element of another program.
        unsafe {
            let kind = self.auto.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_DocumentControlTypeId.0),
            )?;
            let found = page.FindAll(TreeScope_Descendants, &kind)?;
            Ok((0..found.Length()?.min(60))
                .filter_map(|i| found.GetElement(i).ok())
                .collect())
        }
    }

    /// Presses what unfolds the conversation, until nothing new turns up. Returns whether it
    /// pressed anything.
    fn unfold(&self, page: &IUIAutomationElement) -> windows::core::Result<bool> {
        let mut pressed: Vec<String> = Vec::new();
        // SAFETY: searches a live element of another program and presses only buttons whose
        // names say that they show more of the conversation.
        unsafe {
            let request = self.auto.CreateCacheRequest()?;
            request.AddProperty(UIA_NamePropertyId)?;
            request.AddProperty(UIA_BoundingRectanglePropertyId)?;
            let kind = self.auto.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_ButtonControlTypeId.0),
            )?;
            for _ in 0..ROUNDS {
                let found = page.FindAllBuildCache(TreeScope_Descendants, &kind, &request)?;
                let mut any = false;
                for i in 0..found.Length()? {
                    let Ok(e) = found.GetElement(i) else { continue };
                    let name = string_prop(&e, UIA_NamePropertyId).unwrap_or_default();
                    if !unfolds(&name) {
                        continue;
                    }
                    // Each one once: a second press folds it again.
                    let r = e.CachedBoundingRectangle().unwrap_or_default();
                    let id = format!("{name} {}", r.right - r.left);
                    let many = pressed.iter().filter(|p| **p == id).count();
                    let same = (0..i)
                        .filter_map(|j| found.GetElement(j).ok())
                        .filter(|e| string_prop(e, UIA_NamePropertyId).as_deref() == Some(&name))
                        .count();
                    if many > same {
                        continue;
                    }
                    if let Ok(p) =
                        e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                        && p.Invoke().is_ok()
                    {
                        pressed.push(id);
                        any = true;
                    }
                }
                if !any {
                    break;
                }
                std::thread::sleep(UNFOLD_TIME);
            }
        }
        Ok(!pressed.is_empty())
    }
}
