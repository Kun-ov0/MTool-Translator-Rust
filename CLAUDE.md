你正在用 GPUI（Rust）开发一个翻译工具 mtool。在生成任何 UI 代码之前，请严格遵守以下设计原则。

\## 设计主张

界面应当原生、克制、精确，由内容、层级与交互承担体验，装饰只用于支持它们。先清晰，后个性；先组合，后发明；先 token，后数值；桌面约定优先于网页惯例；状态必须可见；反馈必须真实。

\## 硬性规则（不可偏离）

1\. 所有颜色、圆角、字体、间距必须从 theme token 读取，禁止在组件代码中写 rgb(...)、px(...) 等字面量。

2\. 关键操作（复制译文、切换语言、重试翻译）必须常驻可见，不能只在 hover 时出现。键盘和指针都必须可达。

3\. 不使用页面跳转组织流程。mtool 是一个持续存在的桌面工作台，所有操作在同一个窗口内完成，用 pane 和状态切换代替路由。[reference:3]

4\. 明确声明焦点所有者和各滚动区域的滚动所有者。翻译工具的快捷键（如 Cmd+Enter 触发翻译）必须绑定到正确的焦点上下文。

5\. 每行只放一个可见主操作；次要命令收进 DropdownMenu 或 ContextMenu，不要放一排 hover-only 图标按钮。

6\. 按钮使用箭头光标，只有真正的链接使用手形光标。

7\. 圆角、间距、字号使用有限的主题档位（sm/md/lg/xl），不要为每个元素发明新数值。[reference:7]

8\. 状态（翻译中、成功、失败、空、只读）必须有清楚且一致的视觉表达，不能依赖弹窗打断流程来传达状态。

\## 组件与主题约定

\- 组件库：使用 adabraka-ui（或 gpuicn）。优先组合已有组件（Button、Select、Input、IconButton、Tooltip、Toast），只有行为确实不同才封装新的 primitive。

\- 主题：初始化时安装 light/dark 语义主题。adabraka-ui 使用 install_theme(cx, Theme::dark())；gpuicn 通过 assets/theme.css 和 gpuicn theme set --radius 0.5rem --appearance dark 生成主题。

\- 图标：使用 Lucide 图标集，禁止用 emoji 充当图标。

\- 字体：全局统一使用内嵌 MiSans（Regular / Medium / Semibold / Bold，见 `src-gpui/src/fonts.rs` 与 `src-gpui/build.rs`），正文行高 1.5 左右。

\## 禁止清单

\- 禁止白底 + 紫色渐变。

\- 禁止“大标题 + 三卡片”的默认首屏结构。

\- 禁止 emoji 充当图标或语言标识。

\- 禁止在组件内硬编码颜色、圆角、间距。

\- 禁止 hover-only 的关键操作。

\- 禁止无意义的装饰性动画；动效只用于解释状态变化或引导注意力。

## 开发环境与目标平台

- 本项目开发的是 **Windows 桌面版**（Rust + GPUI，Windows x64 GUI exe，交付到 `Release/`）。
- 开发环境为 **Windows 下的 WSL（Linux）**，代码位于 `/code/MTool-Translator-K`；通过 Windows 侧的 Rust/Cargo 工具链构建 Windows 版本（如 `powershell.exe` 调用 `cargo.exe build --release --workspace`），WSL 内仅做源码编辑与必要的静态检查。
- **禁止构建或保留 Linux 版本**：不要执行 Linux 目标的构建，不要保留 `target/debug` 等 Linux 构建产物；验证与交付一律使用 Windows 构建产物（`Release/mtool-translator.exe` 及绿色包目录/zip）。