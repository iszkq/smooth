# 贡献指南

修改前建议先读[内部设计](docs/DESIGN.md)，了解各模块的职责和一些必须保持的行为。缺陷和功能建议可提交到本仓库的 GitHub Issues。

## 构建与试用

安装 [Rust](https://rustup.rs/) 和 Visual Studio C++ 生成工具。

```powershell
cargo build -p smooth-shell --profile fast
.\target\fast\smooth.exe --try
```

开发时优先用 `--try`，不接管快捷键或替换任务栏。如需手动恢复原生任务栏，运行 `smooth --restore`。

## 提交前检查

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked
```

- 与 Windows 无关的逻辑放在 `core`；可复现的缺陷应加回归测试。
- 界面改动请附截图，如 `smooth --render home out.png`。建议检查亮色、深色以及较长译文（如 `de` 或 `ru`）；渲染命令会列出放不下的文本。
- 动画或定时器改动要检查空闲 CPU 占用；任务栏相关改动要检查进程被强制结束后原生任务栏能否恢复。
- `unsafe` 尽量限制在最接近系统调用的 `platform`、`compose` 和 `shell` 的窗口代码中。
- 新增依赖需说明原因。

## 翻译

界面文字通过 `tr("…")` 查找，英文为键，译文在 `crates/core/src/lang/`，每条一行。带变量的句子应保留在同一个键，使用 `{}` 占位，不要拆句拼接。

新增语言可参照 `lang/pl.txt`，并把语言名加入 `i18n.rs` 的 `languages!`。设置页、Windows 语言检测和预览命令会使用这份清单。语言文件的元数据包括：

- `@tags`：Windows 语言标签，例如 `zh-TW|zh-HK`；和文件名不同时才需要。
- `@plural`：复数规则，可用 `one`、`one-other`、`french`、`czech`、`polish`、`east-slavic`。
- `@half_days`：十二小时制格式，例如 `上午{}|下午{}`；不填写时用 `{} AM` 和 `{} PM`。
- `@long_date`、`@month_year`、`@months`、`@months_nominative`、`@days`、`@days_short`、`@units`：日期、星期和单位格式。
- `@add_…`：自然语言添加事项和启动计时器时识别的词，使用逗号分隔。不适用的词条可留空。

可运行 `smooth --render settings-general out.png zh-cn`，也可检查 `quick`、`home`、`settings-bar` 和 `settings-ai` 等空间较紧的页面。

## 发布流程

1. 在[更新日志](CHANGELOG.md)顶部增加 `## x.y.z`，供 GitHub 发布和程序内更新说明使用；内容用标题、列表和段落即可。
2. 将 `Cargo.toml` 的版本设为相同的值，通过 `cargo check` 同步 `Cargo.lock`，并验证成品。
3. 提交后创建 `vx.y.z` 标签；确认需要发布时，才将分支和标签推到 `origin`。

[发布工作流](.github/workflows/release.yml)会在标签推送后检查版本、运行测试、构建和上传发布文件。仅推送 `main` 不会发布安装文件。更新器不降级；若发现已发布的版本有问题，请撤下该发布并使用更高版本号发布修复版。

## 报告问题

请注明 Windows 的版本（运行 `winver`）、屏幕数量与缩放、可复现步骤，以及用 `--try` 能否复现。程序异常退出时，可以检查 `%LOCALAPPDATA%\Smooth\crash.txt`，提交前请先移除个人信息。

贡献代码按[项目许可证](LICENSE)发布。
