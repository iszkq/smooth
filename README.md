<p align="center"><img src="docs/images/banner.webp" width="100%" alt="Smooth 玻璃任务栏与动态胶囊预览"></p>
<h1 align="center">Smooth</h1>
<p align="center">为 Windows 11 设计的玻璃任务栏、动态胶囊和快捷面板。</p>
<p align="center"><a href="https://github.com/iszkq/smooth/releases">发布版本</a> · <a href="CHANGELOG.md">更新日志</a> · <a href="https://github.com/iszkq/smooth/issues">问题反馈</a></p>

![深色主题下的快速设置、主页和开始菜单](docs/images/dark.jpg)

Smooth 使用 Rust 和 Windows 原生合成器绘制，不依赖浏览器引擎。此仓库基于 [上游 Smooth](https://github.com/fursonek/smooth) 修改，保留原项目的许可证和署名。

## 快速开始

在 [发布页](https://github.com/iszkq/smooth/releases) 查找适合你电脑的版本。没有可下载的发布时，可以按下文从源码构建。支持 Windows 11 x64；发布工作流也尝试构建 ARM64 版。

如果仓库是私有的，浏览器下载需要登录有权限的 GitHub 账号；应用内检查更新需要本机的 GitHub CLI（`gh`）已登录同样有权限的账号。Smooth 不保存 GitHub 密码或令牌。

| 操作 | 方法 |
| --- | --- |
| 试用，不替换原生任务栏或接管快捷键 | `smooth.exe --try` |
| 直接运行，不安装 | 双击 `smooth.exe` |
| 安装到当前用户 | **设置 → 常规 → Windows → 安装**，也可运行 `smooth.exe --install` |
| 退出 | `smooth.exe --quit` |
| 卸载 | Windows 的「已安装的应用」，或 `smooth.exe --uninstall` |
| 手动恢复原生任务栏 | `smooth.exe --restore` |

安装后可从开始菜单启动 Smooth，并可在 Windows 设置中卸载；单纯试用不需要安装。程序未签名，第一次运行时 Windows 可能会提示。

## 主要功能

- **任务栏**：可在屏幕上方或下方显示，可调整布局和缩放。可拖动各块和应用图标，自定义顺序。应用图标下方的短线表示运行状态；收到可识别的新通知或任务栏提醒时，图标右上角显示小红点，切换到该应用后消失。红点不是未读计数，Smooth 不读取微信聊天记录。
- **动态胶囊**：显示音乐、计时器、音量、截图和应用通知，也可展开主页，查看暂存区、待办和日历。
- **开始与搜索**：从应用栏所在的胶囊展开；可搜索应用、文件、系统工具或做简单计算。右键提供固定或打开文件位置等操作。
- **窗口切换与快捷设置**：`Alt+Tab` 可显示窗口预览；常用的声音、网络和亮度设置集中在面板里。
- **状态小组件**：按需显示日期、天气、硬件状态、AI 用量和其他信息。

## 通知、截图与剪贴板

- 可在 **设置 → 通知** 选择 Smooth 的横幅或胶囊提醒。自动隐藏 Windows 原生横幅默认关闭；主动开启后可按应用选择，保留 Windows 通知中心。应用自己画的弹窗不受这个开关控制。详见[通知横幅设置](docs/windows-notification-banners.zh-CN.md)。
- 胶囊暂时预览截图，Smooth 默认不自动保存副本。点击胶囊或暂存区里的图片，有匹配的系统截图原图或 Windows 截图工具已有的缓存文件时，直接用 Windows 截图工具打开；否则在 Smooth 内直接预览。要用原生工具编辑，可主动选择「保存副本并编辑」。
- 暂存区与 `Win+V` 共用 Windows 的剪贴板历史，删除和清空同步，不再维护一份独立历史。详见[截图与剪贴板隐私](docs/screenshot-and-clipboard-privacy.zh-CN.md)。
- 屏幕使用时间和搜索选择历史默认关闭。天气、日历等功能在使用相应功能时访问对应服务；更新检查可在 **设置 → 关于** 关闭。

## 从源码构建

安装 [Rust](https://rustup.rs/) 和 Visual Studio C++ 生成工具后执行：

```powershell
cargo build --release --locked -p smooth-shell
.\target\release\smooth.exe --try
```

设置位于 `%LOCALAPPDATA%\Smooth`。正常退出后会恢复被 Smooth 隐藏的原生任务栏；守护进程也会在异常结束时尝试恢复。不想替换任务栏时请使用试用模式。

[贡献指南](CONTRIBUTING.md) · [内部设计](docs/DESIGN.md) · [演示短片说明](film/README.md)

## 许可证与署名

Smooth 按 [GNU GPL v3](LICENSE) 发布。`motion`、`shapes` 和 `compose` 子项目可按 MIT 或 Apache 2.0 使用，以各自的许可说明为准。天气数据来自 [Open-Meteo](https://open-meteo.com/)（CC BY 4.0）。Smooth 是独立项目，与 Microsoft 无隶属或背书关系。
