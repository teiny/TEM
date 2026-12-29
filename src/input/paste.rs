use super::*;
use crate::{
    i18n::tr,
    preferences::interaction::{Interaction, Multiline},
};
use gpui::{PromptButton, PromptLevel};

struct Paste {
    text: String,
    confirm: bool,
}

impl Paste {
    fn new(text: &str, policy: Interaction) -> Self {
        let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
        // Keep line structure for preview, but never let the clipboard send
        // control packets, including an early bracketed-paste terminator.
        text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
        let multiline = text.contains('\n');
        let long = policy.paste_limit > 0 && text.chars().count() > policy.paste_limit as usize;
        if multiline && policy.multiline == Multiline::Flatten {
            text = text.replace(['\n', '\t'], " ");
        }
        Self {
            text,
            confirm: long || (multiline && policy.multiline == Multiline::Preview),
        }
    }

    fn preview(&self) -> String {
        let count = self.text.chars().count();
        let lines = self.text.split('\n').count();
        let sample: String = self.text.chars().take(512).collect();
        let sample = sample.split('\n').take(12).collect::<Vec<_>>().join("\n");
        let clipped = if sample.len() < self.text.len() {
            "…"
        } else {
            ""
        };
        let info = tr(
            format!("{count} 个字符，{lines} 行。粘贴可能执行命令。"),
            format!("{count} characters, {lines} line(s). Pasting may run commands."),
        );
        format!("{info}\n\n{sample}{clipped}")
    }

    fn encode(self, bracketed: bool) -> String {
        if bracketed && !self.text.is_empty() {
            format!("\x1b[200~{}\x1b[201~", self.text)
        } else {
            self.text.replace('\t', " ").replace('\n', "\r")
        }
    }

    // Button 0 and dismissing the native dialog must both leave the PTY untouched.
    fn after_prompt(self, button: Option<usize>, bracketed: bool) -> Option<String> {
        (button == Some(1)).then(|| self.encode(bracketed))
    }
}

impl Tem {
    fn bracketed(&self) -> bool {
        self.active_screen()
            .term
            .mode()
            .contains(TermMode::BRACKETED_PASTE)
    }

    pub(super) fn paste_terminal(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.interactive()
            || self.dialog_open()
            || self.layout(window).overlay
            || !self.focus.is_focused(window)
            || !self.composition.text.is_empty()
        {
            return;
        }
        let paste = Paste::new(text, preferences::interaction());
        let bracketed = self.bracketed();
        if !paste.confirm {
            self.replace_text_in_range(None, &paste.encode(bracketed), window, cx);
            return;
        }
        // Use one prompt for both limits. Keep the exact clipboard snapshot
        // and never deliver it to a different shell after a reconnect.
        let session = self.remote.as_ref().map(|r| r.ports.entity_id());
        let answer = window.prompt(
            PromptLevel::Warning,
            tr("确认粘贴到终端？", "Paste into the terminal?"),
            Some(&paste.preview()),
            &[
                PromptButton::Cancel(tr("取消", "Cancel").into()),
                PromptButton::Ok(tr("粘贴", "Paste").into()),
            ],
            cx,
        );
        self.paste_pending = true;
        cx.spawn_in(window, async move |owner, cx| {
            let button = answer.await.ok();
            let _ = cx.update(|window, cx| {
                let _ = owner.update(cx, |tem, cx| {
                    tem.paste_pending = false;
                    if tem.remote.as_ref().map(|r| r.ports.entity_id()) == session
                        && tem.bracketed() == bracketed
                        && tem.composition.text.is_empty()
                        && let Some(text) = paste.after_prompt(button, bracketed)
                    {
                        tem.replace_text_in_range(None, &text, window, cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_preserves_unicode_and_blocks_bracket_escapes() {
        let paste = Paste::new("中\r\n\x1b[201~\x03", Interaction::default());
        assert!(paste.confirm);
        assert_eq!(paste.encode(true), "\x1b[200~中\n[201~\x1b[201~");
        assert!(Paste::new("echo hi\r", Interaction::default()).confirm);
        assert!(!Paste::new("中文", Interaction::default()).confirm);
    }

    #[test]
    fn multiline_and_length_limits_apply_independently() {
        let mut policy = Interaction {
            multiline: Multiline::Flatten,
            paste_limit: 0,
            ..Interaction::default()
        };
        let flattened = Paste::new("中文\r\nx\n", policy);
        assert!(!flattened.confirm);
        assert_eq!(flattened.encode(false), "中文 x ");
        policy.multiline = Multiline::Direct;
        let direct = Paste::new("a\r\nb", policy);
        assert!(!direct.confirm);
        assert_eq!(direct.encode(false), "a\rb");
        policy.paste_limit = 500;
        let line = "终端".repeat(250);
        assert!(!Paste::new(&line, policy).confirm);
        assert!(Paste::new(&format!("{line}🙂"), policy).confirm);
        assert!(Paste::new(&format!("{line}\nb"), policy).confirm);
        let large = Paste::new(&"a\n".repeat(100000), policy);
        assert!(large.preview().ends_with('…'));
        assert!(large.preview().len() < 256);
    }

    #[test]
    fn dismissing_a_combined_warning_never_sends_a_command() {
        let text = format!("{}\r\necho hi", "a".repeat(5001));
        let paste = || Paste::new(&text, Interaction::default());
        assert!(paste().confirm);
        for bracketed in [false, true] {
            for response in [None, Some(0)] {
                assert_eq!(paste().after_prompt(response, bracketed), None);
            }
            assert_eq!(
                paste().after_prompt(Some(1), bracketed),
                Some(paste().encode(bracketed))
            );
        }
    }
}
