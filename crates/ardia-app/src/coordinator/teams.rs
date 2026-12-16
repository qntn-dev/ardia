use super::AppCoordinator;
use ardia_state::{TabId, tabs::Tab};
use ardia_ui::host::TeamsPresence;
use std::time::Duration;

const READ: &str = r#"post("result", JSON.stringify(location.protocol === "https:" && /(^|\.)teams\.(microsoft\.com|cloud\.microsoft|live\.com)$/.test(location.hostname) ? document.querySelector('[data-tid="me-control-avatar-presence"]')?.getAttribute("aria-label")?.slice(0,128) || "" : ""))"#;

fn teams_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str().is_some_and(|host| {
                [
                    "teams.microsoft.com",
                    "teams.cloud.microsoft",
                    "teams.live.com",
                ]
                .iter()
                .any(|base| {
                    host.strip_suffix(*base)
                        .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'))
                })
            })
    })
}

fn label(value: &str) -> Option<TeamsPresence> {
    use TeamsPresence::*;
    let text = value.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if has(&[
        "do not disturb",
        "donotdisturb",
        "do-not-disturb",
        "niet storen",
        "focusing",
    ]) {
        Some(DoNotDisturb)
    } else if has(&[
        "busy",
        "bezet",
        "in a call",
        "in een gesprek",
        "in a meeting",
        "in een vergadering",
        "presenting",
        "presenteren",
    ]) {
        Some(Busy)
    } else if has(&[
        "away",
        "afwezig",
        "be right back",
        "berightback",
        "zo terug",
    ]) {
        Some(Away)
    } else if has(&["offline", "unknown", "onbekend"]) {
        Some(Offline)
    } else if !has(&["unavailable", "not available", "niet beschikbaar"])
        && has(&["available", "beschikbaar"])
    {
        Some(Available)
    } else {
        None
    }
}

fn eligible(tab: &Tab) -> bool {
    tab.url.contains("teams.")
        && tab.page.has_page()
        && !tab.live.discarded
        && ardia_state::pin_share::is_top_app(tab)
        && teams_url(&tab.url)
}

impl AppCoordinator {
    pub(super) fn teams_badge(&self, tab: &Tab) -> Option<TeamsPresence> {
        if !eligible(tab) {
            return None;
        }
        let mut bridge = self.bridge.lock();
        if let Some(value) = bridge.teams.get(&tab.id) {
            return *value;
        }
        bridge.teams.insert(tab.id.clone(), None);
        drop(bridge);
        let id = tab.id.clone();
        self.post(move |app| app.read_teams(id));
        None
    }

    fn read_teams(&self, id: TabId) {
        let snapshot = self.store.snapshot();
        if !snapshot.settings.show_teams_presence
            || !snapshot.tab(id.as_str()).is_some_and(|tab| eligible(tab))
            || self.engine_tab(&id).is_none()
        {
            if self.bridge.lock().teams.remove(&id).flatten().is_some()
                && let Some(tab) = snapshot.tab(id.as_str())
            {
                self.touch(tab.window_id.clone());
            }
            return;
        }
        let reply = self.evaluate_page(&id, READ);
        let weak = self.weak();
        self.spawn(async move {
            let value = reply.await.and_then(|v| v.as_str().and_then(label));
            let Some(app) = weak.upgrade() else { return };
            let snapshot = app.store.snapshot();
            let Some(tab) = snapshot
                .tab(id.as_str())
                .filter(|t| eligible(t) && snapshot.settings.show_teams_presence)
            else {
                app.bridge.lock().teams.remove(&id);
                return;
            };
            let old = app.bridge.lock().teams.insert(id.clone(), value).flatten();
            if value != old {
                app.touch(tab.window_id.clone());
            }
            let next = id.clone();
            if !app.later_under(
                "ardia-teams",
                crate::counted::token(),
                Duration::from_secs(2),
                move |app| app.read_teams(next),
            ) {
                app.bridge.lock().teams.remove(&id);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teams_presence_only_for_loaded_tiles() {
        use ardia_state::{ProfileId, WindowId, model::TabPin};
        let mut tab = Tab::new(
            TabId::new("t"),
            WindowId::new("w"),
            ProfileId::default_profile(),
            "https://teams.microsoft.com/",
            0,
        );
        assert!(!eligible(&tab));
        tab.pin = Some(TabPin::Row);
        assert!(!eligible(&tab));
        tab.pin = Some(TabPin::TILE);
        assert!(eligible(&tab));
        tab.live.discarded = true;
        assert!(!eligible(&tab));
    }

    #[test]
    fn teams_presence_hosts() {
        for url in [
            "https://teams.microsoft.com/",
            "https://teams.cloud.microsoft/v2",
            "https://a.teams.live.com",
        ] {
            assert!(teams_url(url));
        }
        for url in [
            "http://teams.microsoft.com",
            "https://notteams.live.com",
            "https://teams.microsoft.com.evil.example",
            "https://teams.live.com@example.org",
        ] {
            assert!(!teams_url(url));
        }
        assert!(crate::page_script::posts_its_result(READ));
        assert!(crate::page_script::posts_only_strings(READ));
    }
    #[test]
    fn teams_presence_labels() {
        use TeamsPresence::*;
        for (text, state) in [
            ("Beschikbaar", Available),
            ("In a meeting", Busy),
            ("Niet storen", DoNotDisturb),
            ("Zo terug", Away),
            ("Offline", Offline),
            ("Busy", Busy),
            ("Do not disturb", DoNotDisturb),
            ("Available", Available),
            ("Afwezig", Away),
        ] {
            assert_eq!(label(text), Some(state));
        }
        for text in ["", "Unavailable", "Niet beschikbaar", "other"] {
            assert_eq!(label(text), None);
        }
    }
}
