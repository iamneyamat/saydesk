//! Buttons, links and lists as Windows itself knows them (UI
//! Automation, the interface screen readers use). A thing that has a
//! name on the screen is found here in a moment, exactly, and without
//! asking any AI. Nothing leaves the PC.

use crate::elements::{best_match, same_item, words_beside, Element, ElementKind, Found, ScreenItem};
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

#[allow(non_upper_case_globals)] // Names come from Windows UI Automation.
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

/// The place to press, once the thing itself answers there. After a
/// scroll a page tells the new place before it has drawn it, and a
/// click in that moment lands on what was there before. A clear layer
/// over it (a whole card that is one link) never answers as the thing,
/// so after half a second its place is taken as it is.
unsafe fn aimed(
    uia: &IUIAutomation,
    found: &Element,
    handle: &IUIAutomationElement,
    window: HWND,
) -> Option<Found> {
    unsafe {
        let mut place = settled(found, handle, window)?;
        for round in 0..5 {
            if round > 0 {
                std::thread::sleep(Duration::from_millis(90));
                place = settled(found, handle, window)?;
            }
            let Ok(r) = handle.CurrentBoundingRectangle() else { continue };
            let rect = (r.left as i64, r.top as i64, (r.right - r.left) as i64, (r.bottom - r.top) as i64);
            if let Ok((x, y)) = reachable(uia, handle, rect) {
                (place.x, place.y) = (x, y);
                break;
            }
        }
        Some(place)
    }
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
    ask(Duration::from_millis(7_000), move |uia| {
        // Further down the page or list: bring it into view.
        let further = || -> Option<Found> {
            // SAFETY: a window that closed meanwhile is an error.
            let (items, handles): (Vec<Element>, Vec<IUIAutomationElement>) =
                unsafe { read(uia, HWND(front as *mut _), true) }.into_iter().unzip();
            let found = best_match(&target, None, &items)?;
            let index = items.iter().position(|e| std::ptr::eq(e, found))?;
            unsafe { bring(uia, &handles[index]) }?;
            // Lists make their rows anew while they move, so the old
            // handle may be dead: look for the name again.
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(150));
                // SAFETY: as above.
                let (items, handles): (Vec<Element>, Vec<IUIAutomationElement>) =
                    unsafe { read(uia, HWND(front as *mut _), false) }.into_iter().unzip();
                if let Some(found) = best_match(&target, None, &items) {
                    let index = items.iter().position(|e| std::ptr::eq(e, found))?;
                    return unsafe { aimed(uia, found, &handles[index], HWND(front as *mut _)) };
                }
            }
            None
        };
        // The same number of things twice: the window has settled, and
        // what is not on the screen is looked for below.
        let (mut before, mut looked) = (0, false);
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
            if near.is_none() && !looked && round > 1 && ready && seen > 0 && seen == before {
                looked = true;
                if let Some(found) = further() {
                    return Some(found);
                }
            }
            before = seen;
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
                    if let Some(found) = unsafe { aimed(uia, found, &handles[index], HWND(place as *mut _)) } {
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
        further()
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

fn text_of(item: &IUIAutomationElement) -> Option<String> {
    // SAFETY: calls on an element that is gone are errors.
    unsafe {
        if item.CurrentIsPassword().ok()?.as_bool() {
            return None;
        }
        let value = item
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()
            .and_then(|v| v.CurrentValue().ok())
            .map(|v| v.to_string());
        if value.as_ref().is_some_and(|v| !v.is_empty()) {
            return value;
        }
        item.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .ok()
            .and_then(|t| t.DocumentRange().ok()?.GetText(200_000).ok())
            .map(|t| t.to_string())
            .or(value)
    }
}

/// Things that can be used in one window, with what they hold.
unsafe fn items_in(
    uia: &IUIAutomation,
    window: isize,
    words: &mut Vec<(String, (i64, i64, i64, i64))>,
) -> Vec<(ScreenItem, IUIAutomationElement)> {
    const PROPERTIES: [UIA_PROPERTY_ID; 16] = [
        UIA_IsInvokePatternAvailablePropertyId,
        UIA_IsTextPatternAvailablePropertyId,
        UIA_IsKeyboardFocusablePropertyId,
        UIA_NamePropertyId,
        UIA_BoundingRectanglePropertyId,
        UIA_ControlTypePropertyId,
        UIA_AutomationIdPropertyId,
        UIA_HelpTextPropertyId,
        UIA_IsEnabledPropertyId,
        UIA_IsPasswordPropertyId,
        UIA_HasKeyboardFocusPropertyId,
        UIA_IsValuePatternAvailablePropertyId,
        UIA_ValueIsReadOnlyPropertyId,
        UIA_ValueValuePropertyId,
        UIA_ToggleToggleStatePropertyId,
        UIA_SelectionItemIsSelectedPropertyId,
    ];
    let console = crate::win_apps::is_console_window(window);
    let mut out = Vec::new();
    let mut fill = || -> windows::core::Result<()> {
        unsafe {
            let cache = uia.CreateCacheRequest()?;
            for property in PROPERTIES {
                cache.AddProperty(property)?;
            }
            let shown = uia
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let wanted = uia.CreateAndCondition(&uia.ControlViewCondition()?, &shown)?;
            let root = uia.ElementFromHandle(HWND(window as *mut _))?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &wanted, &cache)?;
            for i in 0..all.Length()?.min(6_000) {
                let Ok(item) = all.GetElement(i) else { continue };
                let control = item.CachedControlType().unwrap_or_default();
                let flag = |p| item.GetCachedPropertyValue(p).ok().and_then(|v| bool::try_from(&v).ok());
                let text = |p| {
                    item.GetCachedPropertyValue(p)
                        .ok()
                        .and_then(|v| windows::core::BSTR::try_from(&v).ok())
                        .map(|v| v.to_string())
                        .unwrap_or_default()
                };
                let mut name = item.CachedName().map(|n| n.to_string()).unwrap_or_default();
                let r = item.CachedBoundingRectangle().unwrap_or_default();
                let rect = (
                    r.left as i64,
                    r.top as i64,
                    (r.right - r.left) as i64,
                    (r.bottom - r.top) as i64,
                );
                let password = item.CachedIsPassword().is_ok_and(|p| p.as_bool());
                let has_value = flag(UIA_IsValuePatternAvailablePropertyId) == Some(true);
                let writable = has_value && flag(UIA_ValueIsReadOnlyPropertyId) == Some(false);
                let kind = match kind_of(control) {
                    _ if console => ElementKind::Other,
                    // A list to pick from is not a place to write in.
                    ElementKind::Field if control == UIA_ComboBoxControlTypeId && !writable => {
                        ElementKind::Choice
                    }
                    ElementKind::Field if has_value && !writable && !password => ElementKind::Other,
                    ElementKind::Field => ElementKind::Field,
                    // Notepad's page, a mail's body, a web page's own
                    // editor: whatever says it can be written in.
                    ElementKind::Frame | ElementKind::Other
                        if writable
                            && control != UIA_ScrollBarControlTypeId
                            && control != UIA_ProgressBarControlTypeId =>
                    {
                        ElementKind::Field
                    }
                    ElementKind::Frame
                        if control == UIA_DocumentControlTypeId
                            && !has_value
                            && item.CurrentIsKeyboardFocusable().is_ok_and(|f| f.as_bool())
                            && item
                                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                                .is_ok() =>
                    {
                        ElementKind::Field
                    }
                    // A web page's own box or button, made of nothing
                    // but plain parts: the box can be written in, the
                    // button can be pressed.
                    ElementKind::Other
                        if control == UIA_GroupControlTypeId || control == UIA_CustomControlTypeId || control == UIA_TextControlTypeId || control == UIA_ImageControlTypeId =>
                    {
                        if flag(UIA_IsInvokePatternAvailablePropertyId) == Some(true) {
                            if rect.3 <= 160 && rect.2 <= 900 { ElementKind::Button } else { ElementKind::Other }
                        } else if flag(UIA_IsTextPatternAvailablePropertyId) == Some(true)
                            && flag(UIA_IsKeyboardFocusablePropertyId) == Some(true)
                            && can_be_edited(&item)
                        {
                            ElementKind::Field
                        } else {
                            ElementKind::Other
                        }
                    }
                    kind => kind,
                };
                if control == UIA_TextControlTypeId && !name.trim().is_empty() {
                    words.push((name.clone(), rect));
                }
                if name.trim().is_empty() {
                    name = text(UIA_HelpTextPropertyId);
                }
                let box_like = matches!(kind, ElementKind::Field | ElementKind::Choice);
                let value = (box_like && !password).then(|| {
                    let value = text(UIA_ValueValuePropertyId);
                    if value.is_empty() && !has_value { text_of(&item).unwrap_or_default() } else { value }
                });
                let on = match kind {
                    ElementKind::Check | ElementKind::Button => item
                        .GetCachedPropertyValue(UIA_ToggleToggleStatePropertyId)
                        .ok()
                        .filter(|_| kind == ElementKind::Check)
                        .and_then(|v| i32::try_from(&v).ok())
                        .map(|state| state == 1)
                        .or_else(|| flag(UIA_SelectionItemIsSelectedPropertyId)),
                    ElementKind::Tab => flag(UIA_SelectionItemIsSelectedPropertyId),
                    _ => None,
                };
                out.push((
                    ScreenItem {
                        name: name.trim().chars().take(200).collect(),
                        kind,
                        rect,
                        auto_id: item.CachedAutomationId().map(|a| a.to_string()).unwrap_or_default(),
                        value: value.map(|v| v.chars().take(4_000).collect()),
                        focused: item.CachedHasKeyboardFocus().is_ok_and(|f| f.as_bool()),
                        off: item.CachedIsEnabled().is_ok_and(|e| !e.as_bool()),
                        password,
                        on,
                        window: window as i64,
                        near: false,
                    },
                    item,
                ));
            }
            Ok(())
        }
    };
    let _ = fill();
    for (item, _) in out.iter_mut() {
        if item.name.is_empty() && matches!(item.kind, ElementKind::Field | ElementKind::Choice) {
            item.name = words_beside(item.rect, words).unwrap_or_default();
            item.near = !item.name.is_empty();
        }
        // A button made of plain parts is called what is written on it.
        if item.name.is_empty() && item.kind == ElementKind::Button {
            let (x, y, w, h) = item.rect;
            let inside = |r: &(i64, i64, i64, i64)| {
                (x..=x + w).contains(&(r.0 + r.2 / 2)) && (y..=y + h).contains(&(r.1 + r.3 / 2))
            };
            let on_it: Vec<&str> =
                words.iter().filter(|(_, r)| inside(r)).map(|(t, _)| t.trim()).take(6).collect();
            item.name = on_it.join(" ").chars().take(120).collect();
        }
    }
    out
}

/// Does its text say that it can be changed?
fn can_be_edited(item: &IUIAutomationElement) -> bool {
    // SAFETY: calls on an element that is gone are errors.
    unsafe {
        item.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .and_then(|t| t.DocumentRange())
            .and_then(|r| r.GetAttributeValue(UIA_IsReadOnlyAttributeId))
            .ok()
            .and_then(|v| bool::try_from(&v).ok())
            == Some(false)
    }
}

/// What the user can use now, in the window in front and its open
/// menus and questions; and the words that can be read there.
pub fn usable(with_words: bool) -> (Vec<ScreenItem>, Vec<String>) {
    let Some(front) = crate::win_apps::current_window().map(|w| w.id()) else {
        return Default::default();
    };
    ask(Duration::from_millis(4_000), move |uia| {
        // A browser tells nothing about its page until it was asked.
        if is_browser(front) {
            for _ in 0..8 {
                // SAFETY: a window that closed meanwhile is an error.
                if unsafe { page_ready(uia, front) } {
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let mut words = Vec::new();
        let mut items = Vec::new();
        let mut places = crate::win_apps::popups_of(front);
        places.push(front);
        for place in places {
            // SAFETY: as above.
            items.extend(unsafe { items_in(uia, place, &mut words) }.into_iter().map(|(i, _)| i));
        }
        let words = if with_words { words.into_iter().map(|(w, _)| w).take(400).collect() } else { Vec::new() };
        Some((items, words))
    })
    .unwrap_or_default()
}

/// Is `inner` the same as `outer`, or a part of it?
unsafe fn part_of(
    uia: &IUIAutomation,
    inner: &IUIAutomationElement,
    outer: &IUIAutomationElement,
    levels: usize,
) -> bool {
    unsafe {
        let Ok(up) = uia.RawViewWalker() else { return false };
        let mut at = inner.clone();
        for _ in 0..=levels {
            if uia.CompareElements(&at, outer).is_ok_and(|same| same.as_bool()) {
                return true;
            }
            match up.GetParentElement(&at) {
                Ok(parent) => at = parent,
                Err(_) => return false,
            }
        }
        false
    }
}

/// A point where a click really lands on this thing: a sticky bar or a
/// cookie question may lie over the middle of it.
unsafe fn reachable(
    uia: &IUIAutomation,
    handle: &IUIAutomationElement,
    (x, y, w, h): (i64, i64, i64, i64),
) -> Result<(i64, i64), String> {
    let mut covered_by = None;
    for (across, down) in [(4, 4), (2, 4), (6, 4), (4, 2), (4, 6), (1, 4), (7, 4), (1, 1), (7, 7)] {
        let (px, py) = (x + w * across / 8, y + h * down / 8);
        if over_saydesk(px, py) {
            // Our own notch lets the click through.
            return Ok((px, py));
        }
        // SAFETY: errors when nothing is there.
        let Ok(top) = (unsafe { uia.ElementFromPoint(POINT { x: px as i32, y: py as i32 }) }) else {
            continue;
        };
        if unsafe { part_of(uia, &top, handle, 12) || part_of(uia, handle, &top, 3) } {
            return Ok((px, py));
        }
        if covered_by.is_none() {
            covered_by = unsafe { top.CurrentName() }.ok().map(|n| n.to_string());
        }
    }
    let by: String = covered_by.unwrap_or_default().trim().chars().take(60).collect();
    Err(if by.is_empty() {
        "Something lies over it. Close that or scroll first.".into()
    } else {
        format!("\"{by}\" lies over it. Close that or scroll first.")
    })
}

/// Where a listed thing is now. An error instead of a guess.
pub fn locate(item: &ScreenItem) -> Result<Found, String> {
    let was = item.clone();
    let front = crate::win_apps::current_window().map(|w| w.id()).ok_or("No window is open.")?;
    let label = item.label();
    let gone = format!("\"{label}\" is not on the screen any more. Look at the new list.");
    ask(Duration::from_millis(4_000), move |uia| {
        let mut answer = Err(gone.clone());
        for round in 0..3 {
            if round > 0 {
                std::thread::sleep(Duration::from_millis(200));
            }
            let mut words = Vec::new();
            let mut places = crate::win_apps::popups_of(front);
            places.push(front);
            let mut items = Vec::new();
            let mut handles = Vec::new();
            for place in places {
                // SAFETY: a window that closed meanwhile is an error.
                for (item, handle) in unsafe { items_in(uia, place, &mut words) } {
                    items.push(item);
                    handles.push(handle);
                }
            }
            let Some(at) = same_item(&was, &items) else { continue };
            if items[at].off {
                answer = Err(format!("\"{}\" is disabled right now.", items[at].label()));
                continue;
            }
            let element = Element {
                name: items[at].label(),
                rect: items[at].rect,
                kind: items[at].kind,
            };
            // SAFETY: as above.
            let window = HWND(items[at].window as isize as *mut _);
            let Some(mut found) = (unsafe { settled(&element, &handles[at], window) }) else {
                continue;
            };
            let rect = unsafe { handles[at].CurrentBoundingRectangle() }
                .map(|r| (r.left as i64, r.top as i64, (r.right - r.left) as i64, (r.bottom - r.top) as i64))
                .unwrap_or(element.rect);
            match unsafe { reachable(uia, &handles[at], rect) } {
                Ok((x, y)) => {
                    (found.x, found.y) = (x, y);
                    return Some(Ok(found));
                }
                Err(why) => answer = Err(format!("Not clicked: \"{}\". {why}", items[at].label())),
            }
        }
        Some(answer)
    })
    .unwrap_or_else(|| Err("The window did not answer. Try again.".into()))
}

/// What has the cursor.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cursor {
    pub name: String,
    pub rect: (i64, i64, i64, i64),
    pub password: bool,
    /// Some(false) = surely no place for text (a button, a link, the
    /// page itself); None = it does not tell.
    pub takes_text: Option<bool>,
}

pub fn cursor() -> Option<Cursor> {
    ask(Duration::from_millis(900), |uia| unsafe {
        let item = uia.GetFocusedElement().ok()?;
        let control = item.CurrentControlType().ok()?;
        let r = item.CurrentBoundingRectangle().unwrap_or_default();
        let value = item.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok();
        let read_only = value.and_then(|v| v.CurrentIsReadOnly().ok()).map(|r| r.as_bool());
        let password = item.CurrentIsPassword().is_ok_and(|p| p.as_bool());
        let takes_text = if password || read_only == Some(false) {
            Some(true)
        } else {
            match kind_of(control) {
                ElementKind::Field => Some(read_only != Some(true)),
                ElementKind::Button | ElementKind::Link | ElementKind::Tab | ElementKind::Check
                | ElementKind::Slider => Some(false),
                // A web page without a chosen box: typing goes nowhere,
                // or worse, presses the page's shortcuts.
                ElementKind::Frame if control == UIA_DocumentControlTypeId && read_only == Some(true) => {
                    Some(false)
                }
                _ => None,
            }
        };
        Some(Cursor {
            name: item.CurrentName().map(|n| n.to_string()).unwrap_or_default(),
            rect: (r.left as i64, r.top as i64, (r.right - r.left) as i64, (r.bottom - r.top) as i64),
            password,
            takes_text,
        })
    })
}

/// Text of the box with the cursor, also when it only tells its value.
pub fn cursor_text() -> Option<String> {
    ask(Duration::from_millis(900), |uia| text_of(&unsafe { uia.GetFocusedElement() }.ok()?))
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
