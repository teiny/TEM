use super::*;
use crate::preferences::network::{Network, Panel, Title};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OptionId {
    Timeout,
    Keepalive,
    MaxMissed,
    Activation,
    TabTitle,
    HideAddress,
    AutoLock,
    AfterLogin,
}

impl OptionId {
    pub(super) const ALL: [Self; 8] = [
        Self::Timeout,
        Self::Keepalive,
        Self::MaxMissed,
        Self::Activation,
        Self::TabTitle,
        Self::HideAddress,
        Self::AutoLock,
        Self::AfterLogin,
    ];

    pub(super) fn title(self) -> (&'static str, &'static str) {
        match self {
            Self::Timeout => ("SSH 连接超时", "SSH connection timeout"),
            Self::Keepalive => ("SSH 心跳间隔", "SSH keepalive interval"),
            Self::MaxMissed => ("SSH 心跳失败次数", "SSH missed keepalives"),
            Self::Activation => ("打开书签", "Open bookmarks"),
            Self::TabTitle => ("SSH 标签标题", "SSH tab title"),
            Self::HideAddress => ("隐藏主机地址", "Hide host addresses"),
            Self::AutoLock => ("自动锁定凭据库", "Lock credential vault"),
            Self::AfterLogin => ("SSH 连接后的侧栏", "Sidebar after SSH login"),
        }
    }

    pub(super) fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Timeout => (
                "新建 TCP 连接或跳板通道时等待的秒数。",
                "Seconds to wait for a new TCP connection or jump channel.",
            ),
            Self::Keepalive => (
                "新会话空闲时发送心跳的间隔，单位为秒。设为 0 可关闭。",
                "Seconds between keepalives on new idle sessions. Set to 0 to disable.",
            ),
            Self::MaxMissed => (
                "新会话允许的连续未响应次数。仅在启用心跳时生效。",
                "Consecutive missed replies allowed on new sessions with keepalives enabled.",
            ),
            Self::Activation => (
                "双击模式下，单击只选中书签。按 Enter 仍可连接。",
                "In double-click mode, one click selects a bookmark. Enter still connects.",
            ),
            Self::TabTitle => (
                "没有书签名时，使用“用户@主机”代替书签名或组合标题。",
                "Without a bookmark name, bookmark and combined titles fall back to user@host.",
            ),
            Self::HideAddress => (
                "隐藏书签列表、标签和状态栏中的地址。编辑、主机密钥核验和终端输出仍会显示地址。",
                "Mask addresses in bookmarks, tabs and the status bar. Editors, host key checks and terminal output still show addresses.",
            ),
            Self::AutoLock => (
                "无操作达到指定时间后锁定凭据库，已连接的会话保持在线。",
                "Lock the vault after inactivity. Existing connections stay open.",
            ),
            Self::AfterLogin => (
                "远程 Shell 就绪后保留当前布局、打开文件面板或收起侧栏。",
                "Keep the current layout, open the file panel or collapse the sidebar when the shell is ready.",
            ),
        }
    }

    pub(super) fn keywords(self) -> &'static str {
        match self {
            Self::Timeout => "ssh tcp timeout jump 跳板 连接 超时",
            Self::Keepalive => "ssh keepalive interval 保活 心跳 间隔",
            Self::MaxMissed => "ssh keepalive count failure 保活 心跳 失败 重试",
            Self::Activation => "bookmark click connect 书签 单击 双击 连接",
            Self::TabTitle => "ssh tab title bookmark hostname username 标签 标题 书签 主机 用户",
            Self::HideAddress => "ssh hide mask ip privacy host 隐私 隐藏 主机 地址 脱敏",
            Self::AutoLock => "vault idle lock credentials password 凭据 密码 锁定 空闲",
            Self::AfterLogin => "ssh sftp files panel sidebar 文件 面板 侧栏 收起",
        }
    }

    pub(super) fn reset(self, s: &mut Settings) {
        let d = Network::default();
        let n = &mut s.network;
        match self {
            Self::Timeout => n.connect_timeout = d.connect_timeout,
            Self::Keepalive => n.keepalive = d.keepalive,
            Self::MaxMissed => n.max_missed = d.max_missed,
            Self::Activation => n.double_click = d.double_click,
            Self::TabTitle => n.title = d.title,
            Self::HideAddress => n.hide_address = d.hide_address,
            Self::AutoLock => n.lock_minutes = d.lock_minutes,
            Self::AfterLogin => n.panel = d.panel,
        }
    }

    pub(super) fn control(self, s: &Settings, cx: &Context<SettingsPage>) -> Div {
        let n = s.network;
        match self {
            Self::Timeout => number(
                n.connect_timeout,
                1,
                120,
                1,
                |s, v| s.network.connect_timeout = v,
                cx,
            ),
            Self::Keepalive => number(n.keepalive, 0, 300, 1, |s, v| s.network.keepalive = v, cx),
            Self::MaxMissed => number(n.max_missed, 1, 30, 1, |s, v| s.network.max_missed = v, cx),
            Self::Activation => choices(
                n.double_click,
                [
                    (false, tr("单击", "Single click")),
                    (true, tr("双击", "Double click")),
                ],
                |s, v| s.network.double_click = v,
                cx,
            ),
            Self::TabTitle => choices(
                n.title,
                [
                    (Title::Bookmark, tr("书签名", "Bookmark")),
                    (Title::Host, tr("主机", "Host")),
                    (Title::UserHost, tr("用户@主机", "User@host")),
                    (Title::Combined, tr("组合", "Combined")),
                ],
                |s, v| s.network.title = v,
                cx,
            ),
            Self::HideAddress => choices(
                n.hide_address,
                [(false, tr("显示", "Show")), (true, tr("隐藏", "Hide"))],
                |s, v| s.network.hide_address = v,
                cx,
            ),
            Self::AutoLock => choices(
                n.lock_minutes,
                [
                    (0, tr("关闭", "Off")),
                    (5, tr("5 分钟", "5 min")),
                    (15, tr("15 分钟", "15 min")),
                    (30, tr("30 分钟", "30 min")),
                    (60, tr("60 分钟", "60 min")),
                ],
                |s, v| s.network.lock_minutes = v,
                cx,
            ),
            Self::AfterLogin => choices(
                n.panel,
                [
                    (Panel::Keep, tr("保持", "Keep")),
                    (Panel::Files, tr("打开 SFTP", "Open SFTP")),
                    (Panel::Collapse, tr("收起", "Collapse")),
                ],
                |s, v| s.network.panel = v,
                cx,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_items_reset_independently_and_support_bilingual_search() {
        let mut s = Settings {
            network: Network {
                connect_timeout: 120,
                keepalive: 0,
                max_missed: 30,
                double_click: true,
                title: Title::Combined,
                hide_address: true,
                lock_minutes: 0,
                panel: Panel::Files,
            },
            ..Default::default()
        };
        assert!(Item::Network(OptionId::Keepalive).matches("SSH 保活 interval"));
        assert!(Item::Network(OptionId::AutoLock).matches("vault 空闲"));
        for option in OptionId::ALL {
            let item = Item::Network(option);
            assert!(item.modified(&s));
            item.reset(&mut s);
            assert!(!item.modified(&s));
        }
        assert_eq!(s, Settings::default());
    }
}
