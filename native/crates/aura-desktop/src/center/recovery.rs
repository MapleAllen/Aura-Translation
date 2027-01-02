//! A failed settings load gets a separate window without the normal desktop
//! worker. Only file categories and generated backup names cross into Rune.
use super::{MARK, style::*};
use crate::startup;
use aura_runtime::{
    diagnostics::{self, Code},
    recovery::{SettingsRepair, Target},
};
use rune::{App, AppSpec, CloseResponse, CpuFirst, Cursor, Cx, El, Tx, col, row};
use std::sync::mpsc::{Sender, channel};

const SIZE: (f32, f32) = (580., 380.);

struct State {
    language: &'static str,
    send: Sender<Option<Target>>,
    target: Option<Target>,
    issue: Option<Code>,
    backups: Vec<String>,
    busy: bool,
}

impl State {
    fn tr(&self, key: &'static str) -> &'static str {
        crate::i18n::text(self.language, key)
    }
    fn approve(&mut self, target: Target) {
        if self.busy || self.target != Some(target) {
            return;
        }
        self.busy = self.send.send(Some(target)).is_ok();
        if !self.busy {
            self.issue = Some(Code::Recovery);
            self.target = None;
        }
    }
    fn finished(&mut self, result: Result<String, String>, next: Option<Target>) {
        self.busy = false;
        self.target = None;
        match result {
            Ok(name) => {
                self.backups.push(name);
                self.target = next;
            }
            Err(error) => {
                self.issue = Some(if error == "recovery_changed" {
                    Code::SettingsConflict
                } else {
                    Code::Recovery
                });
            }
        }
    }
}

fn button(
    p: &Style,
    id: &'static str,
    name: &'static str,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(id)
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.accent)
        .hit()
        .cursor(Cursor::Pointer)
        .center()
        .h(CONTROL)
        .px(14.)
        .border(1., p.edge)
        .radius(RADIUS)
        .hover(p.hover)
        .on_press(action)
        .child(label(name, 14., 550., p.ink))
}

fn render(s: &State, cx: &mut Cx<State>) -> El {
    let p = Style::new(cx.system_dark(), cx.window_size());
    let line = |value: String| label(value, 14., 450., p.dim).w_full().wrap();
    let mut body = col()
        .key("recovery")
        .w_full()
        .h_full()
        .fill(p.canvas)
        .padding(24.)
        .gap(12.)
        .child(label(s.tr("安全恢复"), 19., 650., p.ink))
        .child(line(
            s.tr("翻译和桌面监听未启动。备份可能含有密钥或原文，请妥善保管。")
                .into(),
        ));
    for backup in &s.backups {
        body = body.child(line(
            s.tr("已恢复，原文件已备份到数据目录中的 {0}。")
                .replace("{0}", backup),
        ));
    }
    let mut actions = row().w_full().gap(10.).child(gap()).child(button(
        &p,
        "close-recovery",
        s.tr("关闭"),
        |_, tx| tx.close_window(),
    ));
    if let Some(target) = s.target {
        let (file, explanation) = match target {
            Target::Config => (
                "config",
                "重置应用设置，默认仅在本机翻译，暂停记录历史。保留可用的翻译方案。",
            ),
            Target::Profiles => (
                "profiles",
                "仅根据当前配置重建一个翻译方案。其他方案需从备份手动恢复。",
            ),
            Target::History => unreachable!("history has its own recovery screen"),
        };
        body = body
            .child(label(
                s.tr("修复 {0}.json？").replace("{0}", file),
                16.,
                600.,
                p.ink,
            ))
            .child(line(s.tr(explanation).into()));
        let name = if s.busy {
            "正在备份和修复…"
        } else {
            "备份并重置"
        };
        actions = actions.child(button(&p, file, s.tr(name), move |s, _| s.approve(target)));
    } else {
        let message = match s.issue {
            Some(Code::Recovery) => "未能修复文件。请检查数据目录的写入权限和可用空间后重试。",
            Some(code) => startup::message(code),
            None if cfg!(feature = "dsh-companion") => "请关闭此窗口，再停用并重新启用插件。",
            None => "请关闭此窗口并重新启动 Aura。",
        };
        body = body.child(line(s.tr(message).into()).role("status"));
    }
    body.child(gap())
        .child(if s.busy { actions.inert() } else { actions })
}

fn application(state: State) -> App<State> {
    let mut spec = AppSpec::without_init("Aura Translation", SIZE, render);
    spec.min_size = Some(SIZE);
    spec.with_state(state)
        .args(vec![])
        .cpu_first(CpuFirst::Only)
        .on_close_request(|s, _| {
            if s.busy {
                CloseResponse::Defer
            } else {
                CloseResponse::Close
            }
        })
}

pub(crate) fn run(issue: Code) -> Result<(), Code> {
    let mut plan = if issue == Code::SettingsConflict {
        None
    } else {
        SettingsRepair::inspect()
    };
    let target = plan.as_ref().and_then(SettingsRepair::next_file);
    let (send, rx) = channel();
    rune::orderly_exit();
    rune::set_app_icon(MARK).map_err(|_| Code::Window)?;
    let app = application(State {
        language: startup::language(),
        send: send.clone(),
        target,
        issue: target.is_none().then_some(issue),
        backups: vec![],
        busy: false,
    });
    #[cfg(feature = "dsh-companion")]
    let app = {
        // A recovery window obeys the same shutdown/EOF contract as the normal
        // companion. It never starts a probe or accepts translation requests.
        let quit = app.handle();
        aura_runtime::host::attach(move || quit.quit()).map_err(|_| Code::Startup)?;
        let handle = app.handle();
        app.on_ready(move |_| {
            if aura_runtime::host::ready().is_err() {
                handle.quit();
            } else {
                eprintln!("AURA_RECOVERY_READY");
            }
        })
    };
    let handle = app.handle();
    let worker = std::thread::Builder::new()
        .name("aura-recovery".into())
        .spawn(move || {
            while let Ok(Some(target)) = rx.recv() {
                let Some(plan) = &mut plan else { break };
                let result = plan.repair(target);
                let next = plan.next_file();
                if result.is_err() {
                    diagnostics::record(Code::Recovery);
                }
                handle.update(move |s, _| s.finished(result, next));
            }
        })
        .map_err(|_| Code::Daemon)?;
    let result = app.try_run();
    let _ = send.send(None);
    worker.join().map_err(|_| Code::Daemon)?;
    result.map_err(|_| Code::Window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_displayed_file_can_be_approved_and_each_click_is_consumed_once() {
        for language in ["zh-CN", "en"] {
            let (send, rx) = channel();
            let mut ui = application(State {
                language,
                send,
                target: Some(Target::Config),
                issue: None,
                backups: vec![],
                busy: false,
            })
            .headless_runtime(SIZE, rune::Env::default());
            ui.window_focus(true);
            ui.frame(0.);
            for (file, target, next) in [
                ("config", Target::Config, Some(Target::Profiles)),
                ("profiles", Target::Profiles, None),
            ] {
                assert!(rx.try_recv().is_err());
                assert!(ui.find("service").is_none());
                let ([_, y, _, h], _) = ui.presented(file).unwrap();
                assert!(y >= 0. && y + h <= SIZE.1);
                ui.click(file);
                assert_eq!(rx.try_recv().unwrap(), Some(target));
                ui.update(move |s, _| {
                    s.approve(target);
                    s.finished(Ok(format!("{file}.json.recovery-1798775700-0.bak")), next);
                });
                ui.frame(0.1);
            }
            assert!(rx.try_recv().is_err());
            assert!(ui.find("config").is_none() && ui.find("profiles").is_none());
            assert_eq!(ui.state.backups.len(), 2);
        }
    }
}
