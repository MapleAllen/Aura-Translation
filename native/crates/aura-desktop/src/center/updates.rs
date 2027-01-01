use super::{controls::*, icons::SHIELD, preferences::Field, style::*, *};
use aura_runtime::{
    request::RegisteredTranslation,
    updates::{Installer, Offer, ResultState},
};
use rune::{El, col, row};

#[derive(Default)]
pub(super) struct State {
    registry: aura_runtime::request::CancellationRegistry,
    pending: Option<RegisteredTranslation>,
    offer: Option<Box<Offer>>,
    ready: Option<Box<Installer>>,
    status: Option<(&'static str, bool)>,
}
impl State {
    pub fn version(&self) -> Option<&str> {
        self.ready
            .as_ref()
            .map(|v| v.version())
            .or_else(|| self.offer.as_ref().map(|v| v.version()))
    }
    pub fn cancel(&mut self) {
        self.pending = None;
        self.ready = None;
        self.status = None;
    }
    pub fn finish(&mut self, id: u64, result: Result<ResultState, &'static str>) {
        if self.pending.take_if(|p| p.request_id == id).is_none() {
            return;
        }
        match result {
            Ok(ResultState::Current) => self.status = Some(("已是最新版本", false)),
            Ok(ResultState::Available(offer)) => self.offer = Some(Box::new(offer)),
            Ok(ResultState::Ready(ready)) => self.ready = Some(Box::new(ready)),
            Err(msg) => {
                self.offer = None;
                self.status = Some((msg, true));
            }
        }
    }
}
impl Center {
    pub(super) fn start_update(&mut self, automatic: bool) {
        let Source::Live(send) = &self.source else {
            return;
        };
        if self.update.pending.is_some()
            || self.update.ready.is_some()
            || self.saving.is_some()
            || automatic && (self.update.offer.is_some() || !self.settings.auto_update)
        {
            return;
        }
        self.request += 1;
        let Ok((guard, signal)) = self.update.registry.register(self.request) else {
            return;
        };
        let msg = Message::update(self.update.offer.clone(), signal, self.request, automatic);
        if send.send(msg).is_ok() {
            self.update.pending = Some(guard);
            self.update.status = None;
            if !automatic {
                self.notice = None;
            }
        }
    }
    pub(super) fn approve_install(&mut self) {
        if self.page != Page::Settings
            || self.dirty()
            || self.composing()
            || self.saving.is_some()
            || self.layer != Some(Layer::Dialog(Dialog::Install))
        {
            return;
        }
        self.layer = None;
        let Source::Live(send) = &self.source else {
            return;
        };
        let Some(installer) = self.update.ready.take() else {
            return;
        };
        if send.send(crate::Event::Install(installer)).is_ok() {
            self.saving = Some(Next::Quit);
        }
    }
}

pub(super) fn body(s: &Center, p: &Style, height: f32) -> El {
    let state = &s.update;
    let enabled = s.settings.auto_update;
    let auto = switch(
        p,
        Field::AutoUpdate.anchor(),
        s.tr("自动检查更新"),
        enabled,
        move |s, tx| s.change_setting(Field::AutoUpdate, usize::from(!enabled), tx),
    );
    let mut actions = row().center_y().gap(8.);
    if let Some(version) = state.version() {
        actions = actions.child(label(
            format!("{}{}", s.tr("新版本 v"), version),
            14.,
            550.,
            p.accent,
        ));
    }
    if state.pending.is_some() {
        let (status, cancel) = if state.offer.is_some() {
            ("正在下载", "取消下载")
        } else {
            ("正在检查…", "取消")
        };
        actions = actions
            .child(label(s.tr(status), 13., 450., p.dim).role("status"))
            .child(button(p, "cancel-update", s.tr(cancel), false, |s, _| {
                s.update.cancel()
            }));
    } else if state.ready.is_some() {
        actions = actions
            .child(button(p, "cancel-update", s.tr("取消"), false, |s, _| {
                s.update.cancel()
            }))
            .child(button(
                p,
                "install-update",
                s.tr("退出并安装"),
                true,
                |s, tx| s.dialog(Dialog::Install, tx),
            ));
    } else {
        let label = if state.offer.is_some() {
            "下载更新"
        } else {
            "检查更新"
        };
        actions = actions.child(button(
            p,
            "check-update",
            s.tr(label),
            state.offer.is_some(),
            |s, _| s.start_update(false),
        ));
    }
    let mut body = col()
        .w_full()
        .pb(10.)
        .child(field(p, &SHIELD, s.tr("自动检查更新"), auto).h(height))
        .child(line(p))
        .child(
            row()
                .w_full()
                .center_y()
                .min_h(height)
                .child(label(
                    format!("Aura Translation v{}", env!("AURA_VERSION")),
                    14.,
                    450.,
                    p.dim,
                ))
                .child(gap())
                .child(actions),
        );
    if let Some((msg, error)) = state.status {
        body = body.child(
            label(s.tr(msg), 13., 450., if error { p.warning } else { p.dim })
                .role("status")
                .w_full()
                .wrap(),
        );
    }
    body
}
