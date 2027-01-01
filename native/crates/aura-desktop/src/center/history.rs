use super::{
    archive::{Action, Record, View},
    controls::*,
    icons::*,
    style::*,
    *,
};
use rune::{Align, El, col, el, icon, row, text_input};

pub(super) const STATUS: [&str; 3] = ["全部状态", "成功", "失败"];
#[derive(Default)]
pub(super) struct Recent {
    pub query: TextEdit,
    pub status: usize,
    pub pair: usize,
    pub view: View,
    pairs: Vec<(String, String)>,
    pub running: Option<u64>,
    pub translation: Option<String>,
}
impl Recent {
    fn matches(&self, record: &Record, query: &str) -> bool {
        if (self.status == 1 && !record.success) || (self.status == 2 && record.success) {
            return false;
        }
        if self.pair > 0
            && !self
                .pairs
                .get(self.pair - 1)
                .is_some_and(|(a, b)| *a == record.from && *b == record.to)
        {
            return false;
        }
        query.is_empty()
            || [&record.source, &record.result, &record.service]
                .iter()
                .any(|v| v.to_lowercase().contains(query))
            || record
                .profile
                .as_ref()
                .is_some_and(|v| v.to_lowercase().contains(query))
    }
}
impl Center {
    pub(super) fn leave_history(&mut self) {
        self.stop_replay();
        self.recent = Recent::default();
        let leave = store::Change::History(Action::Leave);
        match &self.source {
            Source::Live(send) => {
                let _ = send.send(Message::change(leave));
            }
            #[cfg(any(feature = "standalone", test))]
            Source::Development(send) => {
                let _ = send.send(Some(leave));
            }
            Source::Examples(_) => {}
        }
    }
    pub(super) fn stop_replay(&mut self) {
        if let Some(id) = self.recent.running.take() {
            self.registry.cancel(id);
            if let Source::Live(send) = &self.source {
                let _ = send
                    .send(crate::editor::Command::Cancel(crate::editor::Key::history(id)).into());
            }
            self.recent.translation = None;
        }
    }
    pub(super) fn retranslate(&mut self, index: usize, tx: &mut Tx) {
        if self.page != Page::History
            || self.history != index
            || self.recent.running.is_some()
            || self.saving.is_some()
            || self.composing()
        {
            return;
        }
        let Some(record) = self.recent.view.records.get(index) else {
            return;
        };
        if self.state.service_paused {
            self.notice = Some(("请先在概览中允许账号翻译。", true));
            return;
        }
        let confirmed = self.layer == Some(Layer::Dialog(Dialog::Reroute(index)));
        if record.reroute && !confirmed {
            return self.dialog(Dialog::Reroute(index), tx);
        }
        let Source::Live(send) = &self.source else {
            return;
        };
        self.layer = None;
        self.request += 1;
        let id = self.request;
        let Ok((registration, signal)) = self.registry.register(id) else {
            return;
        };
        if send
            .send(Message::replay(index, confirmed, registration, signal))
            .is_err()
        {
            self.notice = Some(("翻译失败。", true));
            return;
        }
        self.recent.running = Some(id);
        self.recent.translation = Some(String::new());
        self.notice = None;
        tx.focus("cancel-replay", tx.focus_visible());
    }
    pub(super) fn history_pairs(&self) -> Vec<String> {
        std::iter::once(self.tr("全部语言对").to_owned())
            .chain(
                self.recent
                    .pairs
                    .iter()
                    .map(|(a, b)| format!("{} → {}", self.lang(a), self.lang(b))),
            )
            .collect()
    }
    fn choose_record(&mut self, index: usize, tx: &mut Tx) {
        self.stop_replay();
        self.recent.translation = None;
        self.history = index;
        self.notice = None;
        tx.scroll_to("entry-body", 0., 0.);
    }
    pub(super) fn filter_history(&mut self, tx: &mut Tx) {
        let query = self.recent.query.text.trim().to_lowercase();
        let selected = self
            .recent
            .view
            .records
            .iter()
            .position(|r| self.recent.matches(r, &query))
            .unwrap_or(0);
        self.choose_record(selected, tx);
        tx.scroll_to("history-index", 0., 0.);
    }
    pub(super) fn history_action(&mut self, action: Action, tx: &mut Tx) {
        if self.page != Page::History || self.composing() || self.saving.is_some() {
            return;
        }
        if matches!(action, Action::Delete(_) | Action::Clear | Action::Repair) {
            if self.layer != Some(Layer::Dialog(Dialog::History(action))) {
                return;
            }
            self.layer = None;
        }
        self.stop_replay();
        self.submit(store::Change::History(action), Next::History(action), tx);
    }
    pub(super) fn history_updated(&mut self, action: Action, result: store::Outcome, tx: &mut Tx) {
        let view = match result.and_then(|s| s.history.ok_or(archive::UNAVAILABLE)) {
            Ok(data) => data,
            Err(error) => {
                if matches!(error, archive::STALE | store::CHANGED) || action == Action::Open {
                    self.recent = Recent::default();
                    self.recent.view.failed = true;
                }
                self.notice = Some((error, true));
                tx.focus("refresh-history", true);
                return;
            }
        };
        if let Action::Copy(_) = action {
            self.notice = Some(("已复制", false));
            tx.focus("copy-record", tx.focus_visible());
            return;
        }
        let r = &mut self.recent;
        let old_pair = r.pair.checked_sub(1).and_then(|i| r.pairs.get(i)).cloned();
        r.pairs.clear();
        for row in &view.records {
            let pair = (row.from.clone(), row.to.clone());
            if !r.pairs.contains(&pair) {
                r.pairs.push(pair)
            }
        }
        r.pair = old_pair
            .and_then(|p| r.pairs.iter().position(|v| v == &p))
            .map_or(0, |n| n + 1);
        let previous = view.previous;
        r.view = view;
        // Refresh storage after recording without replacing the text being
        // compared, even if the user has filtered out the new entry.
        if let Some(index) = previous {
            self.history = index;
            return;
        }
        self.filter_history(tx);
        if !matches!(action, Action::Open | Action::AfterReplay(_)) {
            tx.focus("history-search", tx.focus_visible());
        }
        self.notice = match action {
            Action::Delete(_) | Action::Clear => Some(("已删除", false)),
            _ => None,
        };
    }
}

fn tools(s: &Center, p: &Style) -> El {
    let search = text_input(&s.recent.query, font(14., 400.))
        .key("history-search")
        .label(s.tr("搜索历史"))
        .placeholder(
            s.tr(if p.compact {
                "搜索历史"
            } else {
                "搜索原文、译文或方案"
            }),
            p.subtle,
        )
        .color(p.ink)
        .caret_color(p.accent)
        .selection_color(p.selection)
        .single_line()
        .align_y(Align::Center)
        .h(CONTROL - 2.)
        .w(0.)
        .grow(1.)
        .on_edit(|s: &mut Center| &mut s.recent.query)
        .on_input_change(Center::filter_history);
    let mut bar =
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .h(CONTROL)
            .child(
                row()
                    .w(0.)
                    .grow(1.)
                    .h(CONTROL)
                    .px(10.)
                    .center_y()
                    .gap(8.)
                    .fill(p.field)
                    .border(1., p.edge)
                    .radius(RADIUS)
                    .focus_within_ring(1.5, 0., p.accent)
                    .child(icon(&SEARCH, 16.).color(p.dim))
                    .child(search),
            )
            .child(selector(s, p, Menu::RecordStatus, s.tr(STATUS[s.recent.status])).w(126.))
            .child(
                selector(s, p, Menu::LanguagePair, &s.history_pairs()[s.recent.pair])
                    .w(if p.compact { 172. } else { 216. }),
            )
            .child(
                hit(p, "refresh-history", s.tr("重新加载历史"), |s, tx| {
                    s.history_action(Action::Open, tx)
                })
                .size(CONTROL, CONTROL)
                .center()
                .help(s.tr("重新加载历史"))
                .child(icon(&REFRESH, 17.).color(p.accent)),
            );
    if !s.recent.view.records.is_empty() {
        bar = bar.child(button(
            p,
            "clear-history",
            s.tr("清空历史"),
            false,
            |s, tx| s.dialog(Dialog::History(Action::Clear), tx),
        ));
    }
    bar
}

fn detail(s: &Center, p: &Style, v: &Record) -> El {
    let name = v.profile.as_deref().unwrap_or(s.tr("方案已移除"));
    let title = format!("{} → {}", s.lang(&v.from), s.lang(&v.to));
    let mut body = scroll("entry-body").gap(10.);
    let mut sections = vec![
        ("原文", v.source.as_str()),
        (
            "译文",
            if v.success {
                &v.result
            } else {
                s.tr("翻译失败。")
            },
        ),
    ];
    if let Some(text) = s.recent.translation.as_deref() {
        sections.insert(
            0,
            (
                "当前方案译文",
                if text.is_empty() {
                    s.tr("正在翻译…")
                } else {
                    text
                },
            ),
        );
    }
    for (key, passage) in sections {
        body = body
            .child(label(s.tr(key), 13., 550., p.subtle))
            .child(
                label(passage, 16., 400., p.ink)
                    .w_full()
                    .wrap()
                    .selection_color(p.selection)
                    .selectable(true),
            )
            .child(el().h(8.));
    }
    let mut actions = row()
        .w_full()
        .h(CONTROL)
        .center_y()
        .gap(8.)
        .child(
            hit(p, "delete-record", s.tr("删除记录"), |s, tx| {
                s.dialog(Dialog::History(Action::Delete(s.history)), tx)
            })
            .size(CONTROL, CONTROL)
            .center()
            .help(s.tr("删除记录"))
            .child(icon(&TRASH, 17.).color(p.dim)),
        )
        .child(gap());
    if s.recent.running.is_some() {
        actions = actions.child(button(
            p,
            "cancel-replay",
            s.tr("取消翻译"),
            false,
            |s, tx| {
                s.stop_replay();
                tx.focus("retranslate", tx.focus_visible());
            },
        ));
    } else if matches!(s.source, Source::Live(_)) {
        actions = actions.child(
            button(p, "retranslate", s.tr("重新翻译"), false, |s, tx| {
                s.retranslate(s.history, tx);
                tx.scroll_to("entry-body", 0., 0.);
            })
            .help(s.tr("使用当前方案重译")),
        );
    }
    if s.recent.running.is_none()
        && s.persistent()
        && (s.recent.translation.is_some() || v.success && !v.result.is_empty())
    {
        actions = actions.child(button(
            p,
            "copy-record",
            s.tr("复制译文"),
            true,
            |s, tx| {
                if let Some(text) = &s.recent.translation
                    && let Source::Live(send) = &s.source
                {
                    s.saving = Some(Next::History(Action::Copy(s.history)));
                    if send.send(Message::copy(text.clone())).is_err() {
                        s.saved(Err("复制失败"), tx);
                    }
                } else {
                    s.history_action(Action::Copy(s.history), tx);
                }
            },
        ));
    }
    let meta = format!("{name}  ·  {}  ·  {}", v.service, stamp(v.created));
    pages::detail(p)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .child(label(title, 17., 650., p.ink).w(0.).grow(1.).truncate())
                .child(label(
                    s.tr(if v.success { "成功" } else { "失败" }),
                    13.,
                    500.,
                    if v.success { p.accent } else { p.warning },
                )),
        )
        .child(
            label(&meta, 13., 450., p.dim)
                .w_full()
                .truncate()
                .help(meta),
        )
        .child(line(p))
        .child(body)
        .child(line(p))
        .child(actions)
}

fn stamp(ms: u64) -> String {
    use windows::Win32::{Foundation::FILETIME, System::Time::FileTimeToSystemTime};
    let Some(t) = ms
        .checked_mul(10_000)
        .and_then(|n| n.checked_add(116_444_736_000_000_000))
    else {
        return "—".into();
    };
    let ft = FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    };
    let mut d = Default::default();
    // SAFETY: both time structures are initialized and live through the call.
    if unsafe { FileTimeToSystemTime(&ft, &mut d) }.is_err() {
        return "—".into();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} UTC",
        d.wYear, d.wMonth, d.wDay, d.wHour, d.wMinute
    )
}

pub(super) fn body(s: &Center, p: &Style) -> El {
    let r = &s.recent;
    let mut page = col()
        .key("history-page")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(row().w_full().px(p.inset).py(13.).child(tools(s, p)))
        .child(line(p));
    if let Some((msg, error)) = s.notice {
        page = page.child(
            row()
                .key("history-notice")
                .w_full()
                .px(p.inset)
                .py(6.)
                .child(
                    label(
                        s.tr(msg),
                        13.,
                        500.,
                        if error { p.warning } else { p.accent },
                    )
                    .role(if error { "alert" } else { "status" })
                    .w_full()
                    .wrap(),
                ),
        );
    }
    if let Some(backup) = &r.view.backup {
        page = page.child(
            row()
                .key("history-backup")
                .w_full()
                .px(p.inset)
                .py(6.)
                .child(
                    label(
                        s.tr("已恢复，原文件已备份到数据目录中的 {0}。")
                            .replace("{0}", backup),
                        13.,
                        450.,
                        p.accent,
                    )
                    .w_full()
                    .wrap(),
                ),
        );
    }
    let mut entries = scroll("history-index").gap(4.);
    let query = r.query.text.to_lowercase();
    let mut selected = None;
    for (i, v) in r
        .view
        .records
        .iter()
        .enumerate()
        .filter(|(_, v)| r.matches(v, query.trim()))
    {
        let current = i == s.history;
        if current {
            selected = Some(v);
        }
        let name = v.profile.as_deref().unwrap_or(s.tr("方案已移除"));
        let excerpt = v
            .source
            .lines()
            .find(|v| !v.trim().is_empty())
            .unwrap_or("—")
            .chars()
            .take(120)
            .collect::<String>();
        entries = entries.child(
            pages::item(
                p,
                format!("record-{i}"),
                &format!("{excerpt} {name}"),
                current,
                move |s, tx| s.choose_record(i, tx),
            )
            .h(62.)
            .child(
                col()
                    .w_full()
                    .gap(5.)
                    .child(
                        label(
                            excerpt,
                            14.,
                            500.,
                            if current { p.active_ink } else { p.ink },
                        )
                        .w_full()
                        .truncate(),
                    )
                    .child(label(name, 12., 400., p.dim).w_full().truncate()),
            ),
        );
    }
    let content = if let Some(v) = selected {
        row()
            .key("history-records")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .child(pages::index(p, entries, s.tr("近期翻译")))
            .child(detail(s, p, v))
    } else {
        let message = if s.saving.is_some() {
            "正在加载翻译历史…"
        } else if r.view.failed {
            archive::UNAVAILABLE
        } else if r.view.records.is_empty() {
            "暂无翻译历史"
        } else {
            "没有符合当前筛选条件的历史记录。"
        };
        let mut empty = col()
            .key("history-empty")
            .w_full()
            .grow(1.)
            .center()
            .gap(14.)
            .child(label(s.tr(message), 14., 450., p.dim));
        if r.view.repairable {
            empty = empty.child(button(
                p,
                "repair-history",
                s.tr("修复历史记录"),
                false,
                |s, tx| s.dialog(Dialog::History(Action::Repair), tx),
            ));
        }
        empty
    };
    page.child(content)
}
