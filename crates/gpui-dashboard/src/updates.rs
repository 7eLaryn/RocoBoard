//! One network flight at a time. Never run blocking HTTP from a GPUI event handler.
use super::*;
use std::time::Instant;

#[derive(Default)]
struct WildRetry {
    next: Option<Instant>,
    failures: u32,
}

impl WildRetry {
    fn record(&mut self, complete: bool, now: Instant) {
        if complete {
            *self = Self::default();
        } else {
            self.next = Some(now + Duration::from_millis(500 << self.failures.min(3)));
            self.failures = self.failures.saturating_add(1);
        }
    }

    fn due(&self, now: Instant) -> bool {
        self.next.is_some_and(|deadline| now >= deadline)
    }
}

fn selected_revision(data: &DashData, selected: Option<&str>) -> Option<Option<u64>> {
    let id = selected?;
    data.rows
        .iter()
        .chain(&data.wild)
        .find(|row| row["id"].as_str() == Some(id))
        .map(|row| row["rev"].as_u64())
}

impl Dashboard {
    pub(super) fn start_updates(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let Ok((online_mode, initial_failure)) = this.update(cx, |d, _| {
                (!d.url.is_empty(), d.data.online && !d.data.wild_complete)
            }) else {
                return;
            };
            if !online_mode {
                return;
            }
            let mut retry = WildRetry::default();
            if initial_failure {
                retry.record(false, Instant::now());
            }
            let mut backoff = 250u64;
            let mut check_at = Instant::now() + Duration::from_secs(30);
            loop {
                let Ok((url, needs_token)) = this.update(cx, |d, _| {
                    (d.url.clone(), d.token.is_empty() && d.data.online)
                }) else {
                    break;
                };
                if Instant::now() >= check_at {
                    let status = cx
                        .background_executor()
                        .spawn(async { compat::Status::scan() })
                        .await;
                    let _ = this.update(cx, |d, cx| {
                        if d.compatibility != status {
                            d.compatibility = status;
                            cx.notify();
                        }
                    });
                    check_at = Instant::now() + Duration::from_secs(30);
                }
                if needs_token {
                    let base = url.clone();
                    let token = cx
                        .background_executor()
                        .spawn(async move { fetch_token(&base) })
                        .await;
                    let _ = this.update(cx, |d, _| d.token = token);
                }
                cx.background_executor()
                    .timer(Duration::from_millis(backoff))
                    .await;
                let base = url.clone();
                let meta = cx
                    .background_executor()
                    .spawn(async move { fetch_meta(&base) })
                    .await;
                let Ok(fetch) = this.update(cx, |d, cx| {
                    if d.settings_inflight || d.watch_saving || d.quitting {
                        return None;
                    }
                    let force = std::mem::take(&mut d.refresh);
                    if meta.is_none() && !force {
                        if d.data.online {
                            d.data.online = false;
                            d.data.status = "服务连接中断".into();
                            d.token.clear();
                            cx.notify();
                        }
                        return None;
                    }
                    let needs = force
                        || !d.data.online
                        || meta.as_ref().is_some_and(|m| {
                            m.version != d.data.version
                                || m.watch != d.data.watch
                                || m.settings != d.data.settings
                                || m.overlay_enabled != d.data.overlay_enabled
                                || m.overlay_auto_hide_secs != d.data.overlay_auto_hide_secs
                        });
                    if needs {
                        d.loading = true;
                    } else if let Some(m) = &meta {
                        if m.connected != d.data.toolbox_connected
                            || m.upstream_ok != d.data.upstream_ok
                        {
                            d.data.toolbox_connected = m.connected;
                            d.data.upstream_ok = m.upstream_ok;
                            cx.notify();
                        }
                    }
                    (needs || retry.due(Instant::now())).then_some(needs)
                }) else {
                    break;
                };
                backoff = if meta.is_none() {
                    (backoff * 2).min(2000)
                } else {
                    250
                };
                let Some(full) = fetch else { continue };
                // Keep the valid battle list and cached cards on a wild-only retry.
                // A manual refresh or a new server version always takes priority.
                let (data, wild) = cx
                    .background_executor()
                    .spawn(async move {
                        if full {
                            (Some(fetch_data(&url, meta.as_ref())), None)
                        } else {
                            (None, api::fetch_wild(&url))
                        }
                    })
                    .await;
                if this
                    .update(cx, |d, cx| {
                        d.loading = false;
                        if d.settings_inflight || d.watch_saving {
                            d.refresh = true;
                            return;
                        }
                        let before = selected_revision(&d.data, d.selected.as_deref());
                        if let Some(mut data) = data {
                            if !data.online {
                                d.data.online = false;
                                d.data.status = data.status;
                                d.token.clear();
                                if d.control_msg.as_deref() == Some("正在刷新…") {
                                    d.control_msg = None;
                                }
                                cx.notify();
                                return;
                            }
                            retry.record(data.wild_complete, Instant::now());
                            if !data.wild_complete {
                                data.wild = std::mem::take(&mut d.data.wild);
                            }
                            let settings_changed = d.data.settings != data.settings;
                            let update_watch = d.data.watch != data.watch
                                && !d.watch_page_open
                                && d.watch_matches_saved(cx);
                            d.data = data;
                            if update_watch {
                                d.watch_groups =
                                    watch_ui::drafts_from_config(&d.data.watch, false, false, cx);
                                d.watch_active_group = 0;
                            }
                            if settings_changed {
                                d.sync_num_drafts(cx);
                            }
                            d.cards.clear();
                            d.index = None;
                        } else {
                            retry.record(wild.is_some(), Instant::now());
                            let Some(rows) = wild else { return };
                            d.data.wild = rows;
                            d.data.wild_complete = true;
                            if d.wild_page_open {
                                d.index = None;
                            }
                        }
                        d.wild_cards.clear();
                        let after = selected_revision(&d.data, d.selected.as_deref());
                        if before != after {
                            if let Some(id) = d.selected.take() {
                                if after.is_some() {
                                    d.open_detail(id, cx);
                                } else {
                                    d.close_detail();
                                }
                            }
                        }
                        if d.control_msg.as_deref() == Some("正在刷新…") {
                            d.control_msg = None;
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // A monotonic clock keeps glow periods constant even when rendering stalls.
        cx.spawn(async move |this, cx| {
            let origin = Instant::now();
            loop {
                let Ok(delay) = this.update_in(cx, |d, window, cx| {
                    if !d.fx_active
                        || d.selected.is_some()
                        || !window.is_visible()
                        || b(&d.data.settings, "reduce_motion")
                    {
                        return 220;
                    }
                    d.fx_phase = origin.elapsed().as_secs_f32() % 1800.;
                    cx.notify();
                    if window.is_window_active() {
                        66
                    } else {
                        125
                    }
                }) else {
                    break;
                };
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
            }
        })
        .detach();
    }

    pub(super) fn quit_board(&mut self, cx: &mut Context<Self>) {
        if self.quitting {
            return;
        }
        if self.settings_inflight || self.watch_saving {
            self.control_msg = Some("正在保存，请稍后退出".into());
            cx.notify();
            return;
        }
        // The desktop host owns both child processes and flushes its server on return.
        if std::env::var_os("ROCO_BOARD_URL").is_some() || !self.data.online {
            cx.quit();
            return;
        }
        self.quitting = true;
        self.control_msg = Some("正在保存并退出…".into());
        let (url, token) = (self.url.clone(), self.token.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let token = if token.is_empty() {
                        fetch_token(&url)
                    } else {
                        token
                    };
                    post_control(&url, &token, "/api/quit")
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.quitting = false;
                match result {
                    Ok(_) => cx.quit(),
                    Err(e) => {
                        d.control_msg = Some(format!("退出失败 · {e}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn partial_history_retries_are_bounded_and_reset_on_recovery() {
        let start = Instant::now();
        let mut retry = WildRetry::default();
        assert!(!retry.due(start));
        retry.record(false, start);
        let mut calls = Vec::new();
        for tick in 1..=40 {
            let now = start + Duration::from_millis(tick * 250);
            if retry.due(now) {
                calls.push(tick);
                retry.record(false, now);
            }
        }
        assert_eq!(calls, [2, 6, 14, 30]);
        retry.record(true, start);
        assert!(!retry.due(start + Duration::from_secs(60)));
        retry.record(false, start);
        assert!(retry.due(start + Duration::from_millis(500)));
    }

    #[test]
    fn a_recovered_capture_can_update_an_open_detail() {
        let mut data = api::offline(String::new());
        data.rows.push(serde_json::json!({"id":"battle","rev":1}));
        assert_eq!(selected_revision(&data, Some("capture")), None);
        data.wild.push(serde_json::json!({"id":"capture","rev":2}));
        assert_eq!(selected_revision(&data, Some("capture")), Some(Some(2)));
        assert_eq!(selected_revision(&data, Some("battle")), Some(Some(1)));
    }
}
