//! Reading the focused window through Windows UI Automation.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    SAFEARRAY,
};
use windows::Win32::System::Ole::SafeArrayDestroy;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextRange, IUIAutomationTextRangeArray, IUIAutomationValuePattern,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Line, TreeScope_Children,
    UIA_EditControlTypeId, UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_NamePropertyId,
    UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::context::{ElementId, RawRead, Snippet, Source, Status};

const MAX_CHARS: usize = 20_000;
const FOCUSED_CHARS: i32 = 8_000;
const LINES_BEFORE: i32 = 80;
const LINES_AFTER: i32 = 40;
const MAX_NODES: usize = 3_000;

pub fn push_capped(out: &mut Vec<Snippet>, s: Snippet, used: &mut usize, max: usize) {
    if s.text.trim().is_empty() {
        return;
    }
    let remaining = max.saturating_sub(*used);
    if remaining == 0 {
        return;
    }

    let mut text = s.text;
    let mut source = s.source;
    let count = text.chars().count();
    let cut = count > remaining;
    let kept = if cut {
        text = text.chars().take(remaining).collect();
        remaining
    } else {
        count
    };
    if text.trim().is_empty() {
        return;
    }

    if cut
        && let Source::Focused { caret } = source
        && let Some(pos) = caret
        && pos > text.len()
    {
        source = Source::Focused { caret: None };
    }

    *used += kept;
    out.push(Snippet { source, text });
}

struct ComGuard {
    initialized: bool,
}

impl ComGuard {
    fn init() -> Self {
        // SAFETY: initializes COM for the current thread; balanced on drop when it succeeds.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self {
            initialized: hr.is_ok(),
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: balances a successful CoInitializeEx on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}

struct Logger {
    logged: bool,
}

impl Logger {
    fn new() -> Self {
        Self { logged: false }
    }

    fn warn(&mut self, e: &windows::core::Error) {
        if !self.logged {
            self.logged = true;
            crate::log_warn!("UI Automation error: {}", e.code());
        }
    }
}

struct SafeArrayGuard(*mut SAFEARRAY);

impl Drop for SafeArrayGuard {
    fn drop(&mut self) {
        // SAFETY: owns a SAFEARRAY returned by UI Automation and destroys it exactly once.
        unsafe {
            let _ = SafeArrayDestroy(self.0);
        }
    }
}

fn millis(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

fn expired(deadline: Instant) -> bool {
    Instant::now() >= deadline
}

pub fn read(foreground: isize, budget: Duration) -> RawRead {
    let started = Instant::now();
    let deadline = started.checked_add(budget).unwrap_or(started);
    let mut log = Logger::new();
    let com = ComGuard::init();
    let mut result = if com.initialized {
        read_inner(foreground, budget, deadline, &mut log)
    } else {
        unreadable()
    };
    drop(com);
    result.elapsed_ms = started.elapsed().as_millis() as u64;
    result
}

fn unreadable() -> RawRead {
    RawRead {
        status: Status::Unreadable,
        snippets: Vec::new(),
        focus: None,
        elapsed_ms: 0,
    }
}

fn read_inner(foreground: isize, budget: Duration, deadline: Instant, log: &mut Logger) -> RawRead {
    let timeout = millis(budget);
    if expired(deadline) {
        return unreadable();
    }
    // SAFETY: COM is initialized for this thread by the outer guard.
    let automation: IUIAutomation2 =
        match unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) } {
            Ok(automation) => automation,
            Err(e) => {
                log.warn(&e);
                return unreadable();
            }
        };

    if expired(deadline) {
        return unreadable();
    }
    // SAFETY: automation is a live IUIAutomation2 interface pointer.
    if let Err(e) = unsafe { automation.SetConnectionTimeout(timeout) } {
        log.warn(&e);
        return unreadable();
    }
    if expired(deadline) {
        return unreadable();
    }
    // SAFETY: automation is a live IUIAutomation2 interface pointer.
    if let Err(e) = unsafe { automation.SetTransactionTimeout(timeout) } {
        log.warn(&e);
        return unreadable();
    }

    if expired(deadline) {
        return unreadable();
    }
    // SAFETY: automation is a live IUIAutomation2 interface pointer.
    let element = match unsafe { automation.GetFocusedElement() } {
        Ok(element) => element,
        Err(e) => {
            log.warn(&e);
            return unreadable();
        }
    };

    // SAFETY: GetForegroundWindow takes no arguments and has no preconditions.
    let current_foreground = unsafe { GetForegroundWindow() };
    if current_foreground.0 as isize != foreground {
        return unreadable();
    }

    if expired(deadline) {
        return unreadable();
    }
    // SAFETY: element is a live IUIAutomationElement interface pointer.
    let pid = match unsafe { element.CurrentProcessId() } {
        Ok(pid) => pid,
        Err(e) => {
            log.warn(&e);
            return unreadable();
        }
    };
    // SAFETY: GetCurrentProcessId takes no arguments and has no preconditions.
    let own_pid = unsafe { GetCurrentProcessId() };
    if pid == own_pid as i32 {
        return RawRead {
            status: Status::AppBlocked,
            snippets: Vec::new(),
            focus: None,
            elapsed_ms: 0,
        };
    }

    if expired(deadline) {
        return unreadable();
    }
    // SAFETY: element is a live IUIAutomationElement interface pointer.
    let password = match unsafe { element.CurrentIsPassword() } {
        Ok(value) => value.as_bool(),
        Err(e) => {
            log.warn(&e);
            true
        }
    };
    if password {
        let focus = element_id(&element, deadline, log);
        return RawRead {
            status: Status::Password,
            snippets: Vec::new(),
            focus,
            elapsed_ms: 0,
        };
    }

    let focus = element_id(&element, deadline, log);

    let mut snippets = Vec::new();
    let mut used = 0usize;

    if !expired(deadline) {
        // SAFETY: automation is a live interface pointer; foreground is a window handle.
        match unsafe { automation.ElementFromHandle(HWND(foreground as *mut c_void)) } {
            Ok(window) => {
                if !expired(deadline) {
                    // SAFETY: window is a live IUIAutomationElement interface pointer.
                    match unsafe { window.CurrentName() } {
                        Ok(name) => {
                            push_capped(
                                &mut snippets,
                                Snippet {
                                    source: Source::Title,
                                    text: name.to_string(),
                                },
                                &mut used,
                                MAX_CHARS,
                            );
                        }
                        Err(e) => log.warn(&e),
                    }
                }
            }
            Err(e) => log.warn(&e),
        }
    }

    if let Some((text, caret)) = focused_text(&element, deadline, log) {
        push_capped(
            &mut snippets,
            Snippet {
                source: Source::Focused { caret },
                text,
            },
            &mut used,
            MAX_CHARS,
        );
    }

    walk_window(
        &automation,
        foreground,
        deadline,
        log,
        &mut snippets,
        &mut used,
    );

    let has_non_title = snippets
        .iter()
        .any(|snippet| !matches!(snippet.source, Source::Title));
    RawRead {
        status: if has_non_title {
            Status::Ok
        } else {
            Status::Unreadable
        },
        snippets,
        focus,
        elapsed_ms: 0,
    }
}

fn element_id(
    element: &IUIAutomationElement,
    deadline: Instant,
    log: &mut Logger,
) -> Option<ElementId> {
    if expired(deadline) {
        return None;
    }
    // SAFETY: element is a live IUIAutomationElement interface pointer.
    let raw = match unsafe { element.GetRuntimeId() } {
        Ok(raw) => raw,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if raw.is_null() {
        return None;
    }
    let array = SafeArrayGuard(raw);

    let runtime_id = copy_runtime_id(array.0, deadline, log)?;
    drop(array);

    if expired(deadline) {
        return None;
    }
    // SAFETY: element is a live IUIAutomationElement interface pointer.
    let control_type = match unsafe { element.CurrentControlType() } {
        Ok(control_type) => control_type,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };

    Some(ElementId {
        runtime_id,
        is_edit: control_type == UIA_EditControlTypeId,
    })
}

fn copy_runtime_id(
    array: *mut SAFEARRAY,
    deadline: Instant,
    log: &mut Logger,
) -> Option<Vec<i32>> {
    if expired(deadline) {
        return None;
    }
    // SAFETY: array is a live SAFEARRAY pointer with one dimension.
    let lower = match unsafe { windows::Win32::System::Ole::SafeArrayGetLBound(array, 1) } {
        Ok(value) => value,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if expired(deadline) {
        return None;
    }
    // SAFETY: array is a live SAFEARRAY pointer with one dimension.
    let upper = match unsafe { windows::Win32::System::Ole::SafeArrayGetUBound(array, 1) } {
        Ok(value) => value,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if upper < lower {
        return Some(Vec::new());
    }

    let mut ids = Vec::new();
    for index in lower..=upper {
        if expired(deadline) {
            return None;
        }
        let mut value = 0i32;
        // SAFETY: array is live and index is within the bounds read above; value is valid for writes.
        match unsafe {
            windows::Win32::System::Ole::SafeArrayGetElement(
                array,
                &index,
                &mut value as *mut i32 as *mut c_void,
            )
        } {
            Ok(()) => ids.push(value),
            Err(e) => {
                log.warn(&e);
                return None;
            }
        }
    }
    Some(ids)
}

fn focused_text(
    element: &IUIAutomationElement,
    deadline: Instant,
    log: &mut Logger,
) -> Option<(String, Option<usize>)> {
    if expired(deadline) {
        return None;
    }
    // SAFETY: element is live; pattern id is a valid UIA pattern id.
    let pattern = match unsafe {
        element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
    } {
        Ok(pattern) => Some(pattern),
        Err(e) => {
            log.warn(&e);
            None
        }
    };

    if let Some(pattern) = pattern {
        if let Some((text, caret)) = selection_text(&pattern, deadline, log)
            && !text.trim().is_empty()
        {
            return Some((text, caret));
        }
        if !expired(deadline) {
            // SAFETY: pattern is a live IUIAutomationTextPattern interface pointer.
            match unsafe { pattern.DocumentRange() } {
                Ok(range) => {
                    if let Some(text) = range_text(&range, deadline, log)
                        && !text.trim().is_empty()
                    {
                        return Some((text, None));
                    }
                }
                Err(e) => log.warn(&e),
            }
        }
    }

    if expired(deadline) {
        return None;
    }
    // SAFETY: element is live; pattern id is a valid UIA pattern id.
    let value_pattern = match unsafe {
        element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
    } {
        Ok(pattern) => pattern,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if expired(deadline) {
        return None;
    }
    // SAFETY: value_pattern is a live IUIAutomationValuePattern interface pointer.
    let raw = match unsafe { value_pattern.CurrentValue() } {
        Ok(value) => value.to_string(),
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    let text: String = raw.chars().take(FOCUSED_CHARS as usize).collect();
    if text.trim().is_empty() {
        None
    } else {
        Some((text, None))
    }
}

fn selection_text(
    pattern: &IUIAutomationTextPattern,
    deadline: Instant,
    log: &mut Logger,
) -> Option<(String, Option<usize>)> {
    if expired(deadline) {
        return None;
    }
    // SAFETY: pattern is a live IUIAutomationTextPattern interface pointer.
    let selection: IUIAutomationTextRangeArray = match unsafe { pattern.GetSelection() } {
        Ok(selection) => selection,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if expired(deadline) {
        return None;
    }
    // SAFETY: selection is a live IUIAutomationTextRangeArray interface pointer.
    let count = match unsafe { selection.Length() } {
        Ok(count) => count,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if count <= 0 {
        return None;
    }
    if expired(deadline) {
        return None;
    }
    // SAFETY: selection is live and 0 is below the reported length.
    let range = match unsafe { selection.GetElement(0) } {
        Ok(range) => range,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if expired(deadline) {
        return None;
    }
    // SAFETY: range is a live IUIAutomationTextRange interface pointer.
    let clone = match unsafe { range.Clone() } {
        Ok(clone) => clone,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if expired(deadline) {
        return None;
    }
    // SAFETY: range and clone are live text ranges.
    if let Err(e) = unsafe {
        range.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &clone,
            TextPatternRangeEndpoint_Start,
        )
    } {
        log.warn(&e);
        return None;
    }
    drop(clone);

    let before_range = moved_range(
        &range,
        Some(-LINES_BEFORE),
        None,
        deadline,
        log,
    )?;
    let after_range = moved_range(&range, None, Some(LINES_AFTER), deadline, log)?;

    let mut before = range_text(&before_range, deadline, log)?;
    if before.chars().count() >= FOCUSED_CHARS as usize
        && let Some(retry_range) = moved_range(&range, Some(-20), None, deadline, log)
        && let Some(retry) = range_text(&retry_range, deadline, log)
    {
        before = retry;
    }
    let after = range_text(&after_range, deadline, log)?;
    let caret = before.len();
    Some((format!("{before}{after}"), Some(caret)))
}

fn moved_range(
    range: &IUIAutomationTextRange,
    start_lines: Option<i32>,
    end_lines: Option<i32>,
    deadline: Instant,
    log: &mut Logger,
) -> Option<IUIAutomationTextRange> {
    if expired(deadline) {
        return None;
    }
    // SAFETY: range is a live IUIAutomationTextRange interface pointer.
    let moved = match unsafe { range.Clone() } {
        Ok(clone) => clone,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    if let Some(lines) = start_lines {
        if expired(deadline) {
            return None;
        }
        // SAFETY: moved is a live text range; endpoint and unit are valid UIA constants.
        if let Err(e) = unsafe {
            moved.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Line, lines)
        } {
            log.warn(&e);
            return None;
        }
    }
    if let Some(lines) = end_lines {
        if expired(deadline) {
            return None;
        }
        // SAFETY: moved is a live text range; endpoint and unit are valid UIA constants.
        if let Err(e) = unsafe {
            moved.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Line, lines)
        } {
            log.warn(&e);
            return None;
        }
    }
    Some(moved)
}

fn range_text(
    range: &IUIAutomationTextRange,
    deadline: Instant,
    log: &mut Logger,
) -> Option<String> {
    if expired(deadline) {
        return None;
    }
    // SAFETY: range is a live IUIAutomationTextRange interface pointer.
    match unsafe { range.GetText(FOCUSED_CHARS) } {
        Ok(text) => Some(text.to_string()),
        Err(e) => {
            log.warn(&e);
            None
        }
    }
}

fn walk_window(
    automation: &IUIAutomation2,
    foreground: isize,
    deadline: Instant,
    log: &mut Logger,
    snippets: &mut Vec<Snippet>,
    used: &mut usize,
) {
    if expired(deadline) || *used >= MAX_CHARS {
        return;
    }
    // SAFETY: automation is live; foreground is a window handle.
    let window = match unsafe { automation.ElementFromHandle(HWND(foreground as *mut c_void)) } {
        Ok(window) => window,
        Err(e) => {
            log.warn(&e);
            return;
        }
    };
    if expired(deadline) {
        return;
    }
    // SAFETY: automation is a live IUIAutomation2 interface pointer.
    let cache = match unsafe { automation.CreateCacheRequest() } {
        Ok(cache) => cache,
        Err(e) => {
            log.warn(&e);
            return;
        }
    };
    for property in [
        UIA_NamePropertyId,
        UIA_IsOffscreenPropertyId,
        UIA_IsPasswordPropertyId,
    ] {
        if expired(deadline) {
            return;
        }
        // SAFETY: cache is a live IUIAutomationCacheRequest interface pointer.
        if let Err(e) = unsafe { cache.AddProperty(property) } {
            log.warn(&e);
            return;
        }
    }
    if expired(deadline) {
        return;
    }
    // SAFETY: automation is a live IUIAutomation2 interface pointer.
    let condition = match unsafe { automation.ControlViewCondition() } {
        Ok(condition) => condition,
        Err(e) => {
            log.warn(&e);
            return;
        }
    };

    let mut queue = VecDeque::new();
    queue.push_back(window);
    let mut nodes = 1usize;

    'walk: while let Some(parent) = queue.pop_front() {
        if expired(deadline) || *used >= MAX_CHARS {
            break;
        }
        // SAFETY: parent is a live IUIAutomationElement interface pointer.
        let children = match unsafe {
            parent.FindAllBuildCache(TreeScope_Children, &condition, &cache)
        } {
            Ok(children) => children,
            Err(e) => {
                log.warn(&e);
                continue;
            }
        };
        if expired(deadline) {
            break;
        }
        // SAFETY: children is a live IUIAutomationElementArray interface pointer.
        let count = match unsafe { children.Length() } {
            Ok(count) => count,
            Err(e) => {
                log.warn(&e);
                continue;
            }
        };
        for index in 0..count {
            if expired(deadline) || *used >= MAX_CHARS || nodes >= MAX_NODES {
                break 'walk;
            }
            // SAFETY: children is live and index is below the reported length.
            let child = match unsafe { children.GetElement(index) } {
                Ok(child) => child,
                Err(e) => {
                    log.warn(&e);
                    continue;
                }
            };
            nodes += 1;

            if expired(deadline) {
                break 'walk;
            }
            // SAFETY: child is a live IUIAutomationElement interface pointer.
            let is_password = match unsafe { child.CachedIsPassword() } {
                Ok(value) => value.as_bool(),
                Err(e) => {
                    log.warn(&e);
                    continue;
                }
            };
            if is_password {
                continue;
            }

            if expired(deadline) {
                break 'walk;
            }
            // SAFETY: child is a live IUIAutomationElement interface pointer.
            let is_offscreen = match unsafe { child.CachedIsOffscreen() } {
                Ok(value) => value.as_bool(),
                Err(e) => {
                    log.warn(&e);
                    continue;
                }
            };
            if is_offscreen {
                continue;
            }

            if expired(deadline) {
                break 'walk;
            }
            // SAFETY: child is a live IUIAutomationElement interface pointer.
            match unsafe { child.CachedName() } {
                Ok(name) => push_capped(
                    snippets,
                    Snippet {
                        source: Source::Window,
                        text: name.to_string(),
                    },
                    used,
                    MAX_CHARS,
                ),
                Err(e) => log.warn(&e),
            }
            queue.push_back(child);
        }
    }
}

pub fn focused_element(timeout: Duration) -> Option<ElementId> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let com = ComGuard::init();
        let result = if com.initialized {
            focused_element_inner(timeout)
        } else {
            None
        };
        drop(com);
        let _ = tx.send(result);
    });
    rx.recv_timeout(timeout).ok().flatten()
}

fn focused_element_inner(timeout: Duration) -> Option<ElementId> {
    let started = Instant::now();
    let deadline = started.checked_add(timeout).unwrap_or(started);
    let mut log = Logger::new();
    if expired(deadline) {
        return None;
    }
    // SAFETY: COM is initialized for this thread by the guard in `focused_element`.
    let automation: IUIAutomation2 =
        match unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) } {
            Ok(automation) => automation,
            Err(e) => {
                log.warn(&e);
                return None;
            }
        };
    let ms = millis(timeout);
    if expired(deadline) {
        return None;
    }
    // SAFETY: automation is a live IUIAutomation2 interface pointer.
    if let Err(e) = unsafe { automation.SetConnectionTimeout(ms) } {
        log.warn(&e);
        return None;
    }
    if expired(deadline) {
        return None;
    }
    // SAFETY: automation is a live IUIAutomation2 interface pointer.
    if let Err(e) = unsafe { automation.SetTransactionTimeout(ms) } {
        log.warn(&e);
        return None;
    }
    if expired(deadline) {
        return None;
    }
    // SAFETY: automation is a live IUIAutomation2 interface pointer.
    let element = match unsafe { automation.GetFocusedElement() } {
        Ok(element) => element,
        Err(e) => {
            log.warn(&e);
            return None;
        }
    };
    element_id(&element, deadline, &mut log)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippet(source: Source, text: &str) -> Snippet {
        Snippet {
            source,
            text: text.to_owned(),
        }
    }

    #[test]
    fn push_capped_stops_at_cap() {
        let mut out = Vec::new();
        let mut used = 0;
        push_capped(&mut out, snippet(Source::Title, "hello"), &mut used, 5);
        assert_eq!(used, 5);
        assert_eq!(out.len(), 1);
        push_capped(&mut out, snippet(Source::Window, "more"), &mut used, 5);
        assert_eq!(out.len(), 1);
        assert_eq!(used, 5);
        assert_eq!(out[0].text, "hello");
    }

    #[test]
    fn push_capped_cuts_on_character_boundary() {
        let mut out = Vec::new();
        let mut used = 0;
        push_capped(
            &mut out,
            snippet(Source::Focused { caret: Some(8) }, "aé😀b"),
            &mut used,
            3,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "aé😀");
        assert_eq!(out[0].text.chars().count(), 3);
        assert_eq!(used, 3);
        assert_eq!(
            out[0].source,
            Source::Focused { caret: None }
        );
    }

    #[test]
    fn push_capped_keeps_caret_inside_kept_text() {
        let mut out = Vec::new();
        let mut used = 0;
        push_capped(
            &mut out,
            snippet(Source::Focused { caret: Some(1) }, "aé😀b"),
            &mut used,
            2,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "aé");
        assert_eq!(used, 2);
        assert_eq!(out[0].source, Source::Focused { caret: Some(1) });
    }

    #[test]
    fn push_capped_ignores_blank_text() {
        let mut out = Vec::new();
        let mut used = 0;
        push_capped(&mut out, snippet(Source::Title, ""), &mut used, 100);
        push_capped(&mut out, snippet(Source::Window, " \n\t "), &mut used, 100);
        assert!(out.is_empty());
        assert_eq!(used, 0);
    }
}
