use super::*;

pub(crate) fn settle_stranded_peeks(state: &BrowserState) -> Option<BrowserState> {
    let stranded: Vec<(WindowId, TabId)> = state
        .windows
        .values()
        .filter_map(|w| {
            let peek = w.chrome.peek.as_ref()?;
            let source = peek.source_tab_id.as_ref()?;
            (!w.tab_ids.contains(source)).then(|| (w.id.clone(), peek.tab_id.clone()))
        })
        .collect();
    if stranded.is_empty() {
        return None;
    }
    let mut next = state.clone();
    for (window, peek) in stranded {
        if let Some(w) = Arc::make_mut(&mut next.windows).get_mut(&window) {
            Arc::make_mut(w).chrome.peek = None;
        }
        if next.tabs.get(&peek).is_some_and(|t| t.live.peek) {
            Arc::make_mut(&mut next.tabs).shift_remove(&peek);
        }
    }
    Some(next)
}

impl Tx<'_> {
    pub(super) fn settle_peeks(&mut self, gone: &HashSet<TabId>) {
        let ended: Vec<(WindowId, TabId)> = self
            .s
            .windows
            .values()
            .filter_map(|w| {
                let peek = w.chrome.peek.as_ref()?;
                let source_gone = peek
                    .source_tab_id
                    .as_ref()
                    .is_some_and(|s| gone.contains(s));
                (gone.contains(&peek.tab_id) || source_gone)
                    .then(|| (w.id.clone(), peek.tab_id.clone()))
            })
            .collect();
        for (window, peek) in ended {
            if let Some(w) = self.window_mut_as(&window, Topics::CHROME) {
                w.chrome.peek = None;
            }
            if self.s.tabs.get(&peek).is_some_and(|t| t.live.peek) {
                Arc::make_mut(&mut self.s.tabs).shift_remove(&peek);
                self.note_tab(&peek, Topics::LIVE, true);
            }
        }
    }

    pub(super) fn open_peek_at(
        &mut self,
        window: &WindowId,
        url: &str,
        source: Option<TabId>,
        click_px: [f32; 2],
    ) -> Result<TabId, ActionError> {
        let id = self.open_peek(window, url, source)?;
        let click_px = (click_px[0].is_finite() && click_px[1].is_finite()).then_some(click_px);
        if let Some(w) = self.window_mut_as(window, Topics::CHROME)
            && let Some(peek) = w.chrome.peek.as_mut()
        {
            peek.click_px = click_px;
        }
        Ok(id)
    }

    pub(super) fn open_peek(
        &mut self,
        window: &WindowId,
        url: &str,
        source: Option<TabId>,
    ) -> Result<TabId, ActionError> {
        let w = self.require_window(window)?;
        if w.kind == WindowKind::LittleArdia {
            return Err(ActionError::Invalid("Little Ardia doesn't peek"));
        }
        if !w.kind.has_tabs() {
            return Err(ActionError::Invalid("this window doesn't hold tabs"));
        }
        let source = source.or_else(|| w.active_tab().cloned());
        if let Some(source) = &source
            && !w.tab_ids.contains(source)
        {
            return Err(ActionError::Invalid(
                "a peek opens from a tab in its own window",
            ));
        }
        if let Some(old) = w.chrome.peek.as_ref().map(|p| p.tab_id.clone()) {
            Arc::make_mut(&mut self.s.tabs).shift_remove(&old);
            self.note_tab(&old, Topics::LIVE, true);
        }
        let url = self.resolve_url(url);
        let opener = source.as_ref().and_then(|s| self.s.tabs.get(s));
        let profile = opener.map_or_else(|| w.profile_id.clone(), |t| t.profile_id.clone());
        let container = self.owned_container(&profile, opener.and_then(|t| t.container_id.clone()));
        let id = self.ids.tab();
        let mut tab = Tab::new(id.clone(), window.clone(), profile, url, self.now);
        tab.container_id = container;
        tab.zoom = self.s.settings.page_zoom();
        tab.live.peek = true;
        tab.opener_id = source.clone();
        Arc::make_mut(&mut self.s.tabs).insert(id.clone(), Arc::new(tab));
        self.note_tab(&id, Topics::LIVE, true);
        if let Some(w) = self.window_mut_as(window, Topics::CHROME) {
            w.chrome.peek = Some(PeekCard {
                tab_id: id.clone(),
                source_tab_id: source,
                click_px: None,
            });
        }
        self.out.tab = Some(id.clone());
        Ok(id)
    }

    pub(super) fn close_peek(&mut self, window: &WindowId) -> Result<(), ActionError> {
        let w = self.require_window(window)?;
        let Some(peek) = w.chrome.peek.clone() else {
            return Ok(());
        };
        Arc::make_mut(&mut self.s.tabs).shift_remove(&peek.tab_id);
        self.note_tab(&peek.tab_id, Topics::LIVE, true);
        if let Some(w) = self.window_mut_as(window, Topics::CHROME) {
            w.chrome.peek = None;
        }
        Ok(())
    }

    pub(super) fn replace_from_peek(
        &mut self,
        window: &WindowId,
        id: &TabId,
    ) -> Result<(), ActionError> {
        let w = self.require_window(window)?;
        let Some(source) = w
            .chrome
            .peek
            .as_ref()
            .filter(|p| &p.tab_id == id)
            .and_then(|p| p.source_tab_id.as_ref())
            .filter(|s| w.tab_ids.contains(s))
        else {
            return Ok(());
        };
        let old = self.require_tab(source)?;
        let page = self.require_tab(id)?;
        if !page.live.peek
            || page.profile_id != old.profile_id
            || page.container_id != old.container_id
            || page.window_id != old.window_id
        {
            return Err(ActionError::Invalid("Peek no longer belongs to this tab"));
        }
        let split = self.s.split_of(source.as_str()).map(|v| v.id.clone());
        self.swap_places(source, id);
        if let Some(split) = split.and_then(|k| Arc::make_mut(&mut self.s.splits).get_mut(&k)) {
            let origins = &mut Arc::make_mut(split).origins;
            if let Some(origin) = origins.shift_remove(source) {
                origins.insert(id.clone(), origin);
            }
        }
        if let Some(t) = self.tab_mut(id) {
            t.live.peek = false;
            t.opener_id = old.opener_id.clone();
            t.link_opener_id = old.link_opener_id.clone();
            t.close_return_to = old.close_return_to.clone();
            t.live_item = old.live_item.clone();
            t.custom_title = old.custom_title.clone();
            t.custom_icon = old.custom_icon.clone();
            t.tile_letters = old.tile_letters.clone();
            t.reopen_at_pinned_url = old.reopen_at_pinned_url;
            t.muted = old.muted;
            t.created_at = old.created_at;
        }
        let retarget = |slot: &mut Option<TabId>| {
            if slot.as_ref() == Some(source) {
                *slot = Some(id.clone());
            }
        };
        if let Some(win) = self.window_mut(window) {
            win.chrome.peek = None;
            for slot in win
                .chrome
                .selection
                .iter_mut()
                .chain(win.chrome.strip_returns.values_mut())
                .chain(win.active_tab_ids.values_mut())
            {
                if slot == source {
                    *slot = id.clone();
                }
            }
            retarget(&mut win.chrome.selection_anchor);
        }
        let related: Vec<_> = self
            .s
            .tabs
            .values()
            .filter(|t| {
                [&t.opener_id, &t.link_opener_id, &t.close_return_to]
                    .iter()
                    .any(|v| v.as_ref() == Some(source))
            })
            .map(|t| t.id.clone())
            .collect();
        for other in related {
            if let Some(t) = self.tab_mut(&other) {
                retarget(&mut t.opener_id);
                retarget(&mut t.link_opener_id);
                retarget(&mut t.close_return_to);
            }
        }
        let groups: Vec<_> = self
            .s
            .groups
            .values()
            .filter(|g| {
                g.pinned_opener_id.as_ref() == Some(source)
                    || g.shown_tab_ids
                        .as_ref()
                        .is_some_and(|ids| ids.contains(source))
            })
            .map(|g| g.id.clone())
            .collect();
        for key in groups {
            if let Some(g) = self.group_mut(&key) {
                retarget(&mut g.pinned_opener_id);
                for slot in g.shown_tab_ids.iter_mut().flatten() {
                    if slot == source {
                        *slot = id.clone();
                    }
                }
            }
        }
        Arc::make_mut(&mut self.s.tabs).shift_remove(source);
        self.note_tab(source, Topics::TABS, false);
        self.note_window(window, Topics::CHROME);
        self.activate_in_place(id);
        self.out.tab = Some(id.clone());
        Ok(())
    }

    pub(super) fn promote_peek(
        &mut self,
        window: &WindowId,
        behind: bool,
    ) -> Result<TabId, ActionError> {
        let w = self.require_window(window)?;
        let peek = w
            .chrome
            .peek
            .clone()
            .ok_or(ActionError::Invalid("there is no peek to open"))?;
        let tab = self.require_tab(&peek.tab_id)?;
        let index = peek
            .source_tab_id
            .as_ref()
            .filter(|s| w.tab_ids.contains(*s))
            .map(|s| self.after_panes(&w, s))
            .unwrap_or_else(|| self.insertion_index(&w, &tab, false));
        let shown_top_app = w
            .active_tab_ids
            .get(&tab.profile_id)
            .filter(|_| !behind)
            .and_then(|id| self.shown_top_app(id));
        if let Some(t) = self.tab_mut(&peek.tab_id) {
            t.live.peek = false;
            t.link_opener_id = t.opener_id.clone();
            t.unseen = behind;
            t.close_return_to = shown_top_app;
        }
        if let Some(w) = self.window_mut(window) {
            w.chrome.peek = None;
            let at = index.min(w.tab_ids.len());
            w.tab_ids.insert(at, peek.tab_id.clone());
        }
        self.reorder_window(window);
        if !behind {
            self.activate(&peek.tab_id);
        }
        Ok(peek.tab_id)
    }
}
