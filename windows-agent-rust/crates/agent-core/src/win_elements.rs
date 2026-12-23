//! Buttons, links and lists as Windows itself knows them (UI
//! Automation, the interface screen readers use). A thing that has a
//! name on the screen is found here in a moment, exactly, and without
//! asking any AI. Nothing leaves the PC.

use crate::elements::{best_match, Element, ElementKind, Found};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetAncestor, GetClassNameW, GetWindowThreadProcessId, WindowFromPoint, GA_ROOT,
};

/// Programs that hang must not hang SayDesk: the question runs on its
/// own thread and is left alone after `limit`.
fn ask<T: Send + 'static>(
    limit: Duration,
    question: impl FnOnce(&IUIAutomation) -> Option<T> + Send + 'static,
) -> Option<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // SAFETY: COM is opened and closed on this one thread, and
        // every interface made here is gone before it closes.
        unsafe {
            let opened = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let answer = CoCreateInstance::<_, IUIAutomation>(
                &CUIAutomation,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .ok()
            .and_then(|uia| question(&uia));
            let _ = tx.send(answer);
            if opened {
                CoUninitialize();
            }
        }
    });
    rx.recv_timeout(limit).ok().flatten()
}

fn kind_of(control: UIA_CONTROLTYPE_ID) -> ElementKind {
    match control {
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => ElementKind::Button,
        UIA_HyperlinkControlTypeId => ElementKind::Link,
        UIA_TabItemControlTypeId => ElementKind::Tab,
        UIA_CheckBoxControlTypeId | UIA_RadioButtonControlTypeId => ElementKind::Check,
        UIA_ListItemControlTypeId
        | UIA_MenuItemControlTypeId
        | UIA_TreeItemControlTypeId
        | UIA_DataItemControlTypeId => ElementKind::Item,
        UIA_EditControlTypeId | UIA_ComboBoxControlTypeId => ElementKind::Field,
        UIA_SliderControlTypeId | UIA_ThumbControlTypeId => ElementKind::Slider,
        UIA_WindowControlTypeId
        | UIA_PaneControlTypeId
        | UIA_DocumentControlTypeId
        | UIA_ScrollBarControlTypeId
        | UIA_TitleBarControlTypeId => ElementKind::Frame,
        _ => ElementKind::Other,
    }
}

/// Everything with a name inside one window. `hidden` also gives what
/// has to be scrolled to first.
unsafe fn read(
    uia: &IUIAutomation,
    window: HWND,
    hidden: bool,
) -> Vec<(Element, IUIAutomationElement)> {
    let mut out = Vec::new();
    let mut fill = || -> windows::core::Result<()> {
        unsafe {
            let cache = uia.CreateCacheRequest()?;
            for property in [
                UIA_NamePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_ControlTypePropertyId,
            ] {
                cache.AddProperty(property)?;
            }
            let shown = uia
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(hidden))?;
            let wanted = uia.CreateAndCondition(&uia.ControlViewCondition()?, &shown)?;
            let root = uia.ElementFromHandle(window)?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &wanted, &cache)?;
            for i in 0..all.Length()?.min(6_000) {
                let Ok(item) = all.GetElement(i) else { continue };
                let name = item.CachedName().map(|n| n.to_string()).unwrap_or_default();
                if name.trim().is_empty() {
                    continue;
                }
                let r = item.CachedBoundingRectangle().unwrap_or_default();
                let kind = item.CachedControlType().map(kind_of).unwrap_or(ElementKind::Other);
                out.push((
                    Element {
                        name,
                        rect: (
                            r.left as i64,
                            r.top as i64,
                            (r.right - r.left) as i64,
                            (r.bottom - r.top) as i64,
                        ),
                        kind,
                    },
                    item,
                ));
            }
            Ok(())
        }
    };
    let _ = fill();
    out
}

/// Where the thing is now. A window that is still opening, or a page
/// that is still loading, moves it: wait until it stands still.
unsafe fn settled(
    found: &Element,
    handle: &IUIAutomationElement,
    window: HWND,
) -> Option<Found> {
    let place = || {
        let r = unsafe { handle.CurrentBoundingRectangle() }.ok()?;
        (r.right > r.left && r.bottom > r.top).then_some((
            r.left as i64,
            r.top as i64,
            (r.right - r.left) as i64,
            (r.bottom - r.top) as i64,
        ))
    };
    let mut now = found.clone();
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(45));
        let rect = place()?;
        if rect == now.rect {
            break;
        }
        now.rect = rect;
    }
    let mut found = Found::from(&now);
    // A small window may lie over the middle of it (a cookie question,
    // a hint): then press where the thing itself can be seen.
    let (x, y, w, h) = now.rect;
    let open = |x: i64, y: i64| {
        let top = unsafe { WindowFromPoint(POINT { x: x as i32, y: y as i32 }) };
        let root = unsafe { GetAncestor(top, GA_ROOT) };
        root == window || over_saydesk(x, y)
    };
    for (across, down) in [(4, 4), (1, 4), (7, 4), (4, 1), (4, 7), (1, 1), (7, 1), (1, 7), (7, 7)] {
        let (px, py) = (x + w * across / 8, y + h * down / 8);
        if open(px, py) {
            (found.x, found.y) = (px, py);
            break;
        }
    }
    Some(found)
}

/// Scroll a thing into view. Often the name sits on the words inside
/// a row, and only the row itself can be scrolled to.
unsafe fn bring(uia: &IUIAutomation, handle: &IUIAutomationElement) -> Option<()> {
    unsafe {
        let up = uia.ControlViewWalker().ok()?;
        let mut item = handle.clone();
        for _ in 0..4 {
            if let Ok(scroll) =
                item.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
            {
                if scroll.ScrollIntoView().is_ok() {
                    return Some(());
                }
            }
            item = up.GetParentElement(&item).ok()?;
        }
        None
    }
}

/// The window the user works in, its open menus, and the taskbar.
fn places(front: isize) -> Vec<isize> {
    let mut places = crate::win_apps::popups_of(front);
    places.push(front);
    // SAFETY: a fixed class name; a missing taskbar is an error.
    if let Ok(bar) = unsafe { FindWindowW(windows::core::w!("Shell_TrayWnd"), None) } {
        places.push(bar.0 as isize);
    }
    places
}

/// Browsers, and apps that are a browser inside. They tell nothing
/// about their page until they are asked for the first time, and then
/// need a moment.
fn is_browser(window: isize) -> bool {
    let mut name = [0u16; 64];
    // SAFETY: `name` outlives the call.
    let length = unsafe { GetClassNameW(HWND(window as *mut _), &mut name) };
    let name = String::from_utf16_lossy(&name[..length.max(0) as usize]);
    name.starts_with("Chrome_WidgetWin") || name == "MozillaWindowClass"
}

/// Does the browser tell what is on its page yet? Asking also wakes it.
unsafe fn page_ready(uia: &IUIAutomation, window: isize) -> bool {
    let look = || -> windows::core::Result<bool> {
        unsafe {
            let kind = VARIANT::from(UIA_DocumentControlTypeId.0);
            let is_page = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &kind)?;
            let shown = uia
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let page = uia
                .ElementFromHandle(HWND(window as *mut _))?
                .FindFirst(TreeScope_Descendants, &uia.CreateAndCondition(&is_page, &shown)?)?;
            let _ = page.CurrentName()?;
            Ok(page.FindFirst(TreeScope_Children, &uia.ControlViewCondition()?).is_ok())
        }
    };
    look().unwrap_or(false)
}

/// Called again and again while SayDesk listens: a browser in front is
/// asked about its page now, so the first click need not wait for it.
pub fn wake() {
    static LAST: Mutex<Option<(isize, Instant)>> = Mutex::new(None);
    let Some(front) = crate::win_apps::current_window().map(|w| w.id()) else { return };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let awake = last.is_some_and(|(window, at)| window == front && at.elapsed().as_secs() < 10);
    if awake || !is_browser(front) {
        return;
    }
    *last = Some((front, Instant::now()));
    drop(last);
    std::thread::spawn(move || {
        // SAFETY: a window that closed meanwhile is an error.
        ask(Duration::from_secs(2), move |uia| Some(unsafe { page_ready(uia, front) }))
    });
}

/// Find the thing the user named. `near` is where an AI saw it; it
/// decides between two things of the same name.
pub fn find(target: &str, near: Option<(i64, i64)>) -> Option<Found> {
    let target = target.to_string();
    let front = crate::win_apps::current_window()?.id();
    ask(Duration::from_millis(3_500), move |uia| {
        // A browser starts telling about its page only after the first
        // question, so an empty answer is asked again.
        // A window that is still opening shows a handful of things and
        // gets more time.
        let mut seen = 0;
        let browser = is_browser(front);
        for round in 0..9 {
            // Asked before the names are read, so a page that turns up
            // in between gets one more look.
            let ready = !browser || unsafe { page_ready(uia, front) };
            if round > 2 && seen > 25 && (!browser || round > 6) {
                break;
            }
            if round > 0 {
                std::thread::sleep(Duration::from_millis(250));
            }
            seen = 0;
            let mut all = Vec::new();
            for place in places(front) {
                // SAFETY: a window that closed meanwhile is an error.
                let (items, handles): (Vec<Element>, Vec<IUIAutomationElement>) =
                    unsafe { read(uia, HWND(place as *mut _), false) }.into_iter().unzip();
                if place == front {
                    seen = items.len();
                }
                if let Some(found) = best_match(&target, near, &items) {
                    let index = items.iter().position(|e| std::ptr::eq(e, found))?;
                    if let Some(found) = unsafe { settled(found, &handles[index], HWND(place as *mut _)) } {
                        return Some(found);
                    }
                }
                all.extend(items);
            }
            if near.is_some() {
                // Not where the AI pointed, but the only thing here
                // with that name.
                // Bare words are not: the switch beside them has no
                // name of its own, and the AI pointed at that.
                if let Some(found) =
                    best_match(&target, None, &all).filter(|f| f.kind != ElementKind::Other)
                {
                    return Some(Found::from(found));
                }
                // The AI saw it: no need to wait for a name. But its
                // place can be one row off, so a page that has not
                // told its names yet is waited for.
                if seen > 0 && (ready || round >= 6) {
                    return None;
                }
            }
            if seen > 60 && ready {
                break;
            }
        }
        // Further down the page or list: bring it into view.
        // SAFETY: as above.
        let (items, handles): (Vec<Element>, Vec<IUIAutomationElement>) =
            unsafe { read(uia, HWND(front as *mut _), true) }.into_iter().unzip();
        let found = best_match(&target, None, &items)?;
        let index = items.iter().position(|e| std::ptr::eq(e, found))?;
        unsafe { bring(uia, &handles[index]) }?;
        // Lists make their rows anew while they move, so the old handle
        // may be dead: look for the name again.
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(150));
            // SAFETY: as above.
            let (items, handles): (Vec<Element>, Vec<IUIAutomationElement>) =
                unsafe { read(uia, HWND(front as *mut _), false) }.into_iter().unzip();
            if let Some(found) = best_match(&target, None, &items) {
                let index = items.iter().position(|e| std::ptr::eq(e, found))?;
                return unsafe { settled(found, &handles[index], HWND(front as *mut _)) };
            }
        }
        None
    })
}

/// All named things in the front window that can be seen now.
pub fn visible() -> Vec<Element> {
    let Some(front) = crate::win_apps::current_window() else { return Vec::new() };
    let front = front.id();
    // SAFETY: a window that closed meanwhile is an error.
    ask(Duration::from_millis(3_000), move |uia| {
        Some(unsafe { read(uia, HWND(front as *mut _), false) }.into_iter().map(|(e, _)| e).collect())
    })
    .unwrap_or_default()
}

/// Name of what is at a point, for the "is this risky?" check.
pub fn name_at(x: i64, y: i64) -> Option<Found> {
    ask(Duration::from_millis(600), move |uia| unsafe {
        let item = uia.ElementFromPoint(POINT { x: x as i32, y: y as i32 }).ok()?;
        let name = item.CurrentName().ok()?.to_string();
        let button = item.CurrentControlType().ok().map(kind_of) == Some(ElementKind::Button);
        (!name.trim().is_empty()).then_some(Found { x, y, name, button })
    })
}

/// What the box with the cursor holds now, if it tells. Compared here
/// on the PC only.
pub fn focused_text() -> Option<String> {
    ask(Duration::from_millis(700), |uia| unsafe {
        let item = uia.GetFocusedElement().ok()?;
        if item.CurrentIsPassword().ok()?.as_bool() {
            return None;
        }
        if let Ok(text) = item.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
            return text.DocumentRange().ok()?.GetText(200_000).ok().map(|t| t.to_string());
        }
        let value: IUIAutomationValuePattern =
            item.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
        value.CurrentValue().ok().map(|v| v.to_string())
    })
}

/// The letter just left of the cursor. None at the start, with a
/// piece of text marked (typing replaces it), or if the box does not
/// tell.
pub fn letter_before_cursor() -> Option<char> {
    ask(Duration::from_millis(400), |uia| unsafe {
        let item = uia.GetFocusedElement().ok()?;
        if item.CurrentIsPassword().ok()?.as_bool() {
            return None;
        }
        let text: IUIAutomationTextPattern = item.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let cursor = text.GetSelection().ok()?.GetElement(0).ok()?;
        if !cursor.GetText(1).ok()?.is_empty() {
            return None;
        }
        cursor
            .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)
            .ok()?;
        cursor.GetText(8).ok()?.to_string().chars().last()
    })
}

/// Is this point over one of SayDesk's own windows?
pub fn over_saydesk(x: i64, y: i64) -> bool {
    let mut owner = 0u32;
    // SAFETY: `owner` outlives the call.
    unsafe {
        let window = GetAncestor(WindowFromPoint(POINT { x: x as i32, y: y as i32 }), GA_ROOT);
        GetWindowThreadProcessId(window, Some(&mut owner));
    }
    owner == std::process::id()
}
