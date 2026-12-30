# MTool Translator — Rust + GPUI 重构说明

本文档记录从 Python 单文件版（`MTool-Translator.py`，7700+ 行）到 Rust 工作区 + GPUI（gpui-kit 1.0）的完整重构：目录结构、模块职责、能力对照、构建方式与已知差距。

## 1. 为什么这样分层

参考 Argus 的分层方式，把「纯领域逻辑」「用例编排」「界面」拆成三个 crate，界面不直接碰 HTTP 与文件解析，领域层不依赖 GPUI：

| Crate / 目录 | 职责 | 依赖 |
|---|---|---|
| `crates/mtool-core` | 领域层：MTool JSON 文档、跳过规则、占位符保护/还原、批量切分与编号解析、翻译缓存、模型价格估算、提示词、13 种翻译引擎、译文质量评分（`quality.rs`）、LLM 精修消息与校验（`refine.rs`）、Embedding 智能免翻（`embed_skip.rs`） | reqwest(rustls)、tokio、serde、regex、hmac/sha 等，**不依赖 UI** |
| `crates/mtool-app` | 编排层：`AppConfig` 持久化（DPAPI 加密密钥）、术语表检索、翻译任务调度（并发/重试/断点续译/暂停取消/进度事件 + 双引擎 A/B 并行 + LLM 精修阶段 + Embedding 免翻过滤） | mtool-core、tokio、futures、base64、windows-sys |
| `crates/mtool-plugins` | 原生插件库 + 4 个可执行文件：示例翻译引擎、Unity/RPG Maker 文本提取、RPG Maker 内嵌汉化与 XUnity 注入、万能本地化（Unity/RPGMV/JSON/CSV/TXT/Krkr）、纯 Rust XP3 解包/打包 | serde、serde_json、regex、encoding_rs、flate2、md-5，**不依赖 Python** |
| `src-gpui` | 界面层：`TranslatorApp` 视图、六个页面（工作台 / 工具箱 / 引擎配置 / 术语表 / 质量检测 / 设置）、原生文件选择、异步事件回填 | gpui-kit 1.0、mtool-app、mtool-plugins |
| `plugins/` | Rust 插件清单与可执行文件、XUnity 运行时模板（`xunity_template`）；旧 Python 插件已移除 | Rust 插件 / 模板资产 |
| `CF-Worker代理/`、`MTool-Translator.py` | 原样保留：Cloudflare Worker 谷歌/必应代理；原 Python 版主程序作为行为参考 | JS / Python，与 Rust 版互不依赖 |

## 2. 目录结构

```
.
├── Cargo.toml                 # workspace: mtool-core / mtool-app / mtool-plugins / mtool-translator
├── rust-toolchain.toml        # 固定 nightly（gpui-pre-macros 依赖未稳定的标准库特性）
├── crates/
│   ├── mtool-core/src/
│   │   ├── text.rs            # 占位符保护/还原、is_code_or_noise、should_skip_translation、detect_lang
│   │   ├── document.rs        # MtoolDocument 读写、Unity 模式识别、译文质量检测 detect_issues
│   │   ├── batch.rs           # prepare_batches、parse_batch_result（编号/多行/标签块解析）
│   │   ├── prompt.rs          # 系统提示词、单条/批量消息构造、no_think_fields（关闭思考模式）
│   │   ├── cache.rs           # 跨会话翻译缓存与污染条目清理
│   │   ├── pricing.rs         # 模型价格表与费用估算
│   │   ├── quality.rs         # assess_quality 译文质量评分（0-100 + 扣分原因）
│   │   ├── refine.rs          # 精修提示词/单条批量消息构造、clean_refine_leak、refine_accepts
│   │   ├── embed_skip.rs      # EmbeddingFilter（Ollama /api/embeddings 余弦相似度免翻）
│   │   ├── lang.rs            # 语言代码与显示名
│   │   ├── error.rs           # EngineError + ErrorKind 分类（auth/rate_limit/timeout/network…）
│   │   └── engine/
│   │       ├── mod.rs         # Translator trait（translate / translate_batch / complete）、EngineKind、EngineConfig、注册表与预设
│   │       ├── openai.rs      # OpenAI 兼容 Chat Completions（translate + complete 通用对话补全）
│   │       ├── gemini.rs      # Google Gemini generateContent
│   │       ├── ollama.rs      # Ollama（复用 /v1 OpenAI 兼容端点）
│   │       └── traditional.rs # 谷歌、必应、MyMemory、百度、有道、DeepL、Azure、腾讯(TC3)、阿里(RPC)、IBM Watson
│   ├── mtool-app/
│   │   ├── src/config.rs      # AppConfig（双引擎/精修/Embedding 配置，DPAPI 加密密钥）
│   │   ├── src/runner.rs      # spawn_job(_with)、JobControl、JobEvent、双引擎分片、精修阶段、Embedding 过滤
│   │   └── tests/runner_integration.rs  # mock 引擎集成测试（单引擎/批量/缓存/双引擎/精修/取消）
│   └── mtool-plugins/src/
│       ├── text.rs            # TextQualityFilter（严格/标准/激进）、译文清洗/解码、合法文本判断
│       ├── extract.rs         # Unity / RPG Maker 提取核心 + 9 种导出格式 + meta
│       ├── embed.rs           # RPG Maker JSON 写回/黑名单/备份恢复、XUnity 部署/注入/启动/junction
│       ├── localize.rs        # 万能本地化：探测/提取/写回、Unity 多通道扫描、DLL #US 堆、RPGMV/JSON/CSV/TXT/Krkr
│       ├── xp3.rs             # 纯 Rust XP3 解包/打包（zlib + adler32、防 zip-slip、拒绝加密档）
│       └── bin/               # example_engine / extract / embed / localizer 四个 CLI
└── src-gpui/src/
    ├── main.rs                # tokio runtime、gpui_kit::application、主题与窗口
    ├── app.rs                 # TranslatorApp 状态、订阅、任务控制、测试连接、文件摘要、质量检测、工具箱任务
    └── views.rs               # Render 实现与六个页面（含 Rust 原生工具箱）
```

## 3. 数据流

```
选择文件 → MtoolDocument::load → 统计/Unity 模式识别
        → spawn_job（tokio 任务）
             ├─ 跳过规则过滤（should_skip_translation）
             ├─ 断点进度合并（<文件名>.progress.json）
             ├─ Embedding 智能免翻过滤（可选，Ollama 向量相似度）
             ├─ 缓存命中（translation_cache.json）
             ├─ 翻译阶段：单引擎 或 双引擎 A/B（偶数→A，奇数→B，各自并发与批量）
             │    ├─ protect_text → 引擎 translate / translate_batch（含退避重试） → restore_text
             │    └─ 写入内存 map / 缓存 / 滚动上下文
             ├─ 精修阶段（可选）：assess_quality 筛低分 → Translator::complete 批量精修 → refine_accepts 采纳
             ├─ JobEvent（Log/Started/Phase/Progress/RefineProgress/Finished/Failed）→ mpsc → GPUI 视图刷新
             └─ 保存进度、缓存与 <名称>.translated.json
```

## 4. 与 Python 版的能力对照

| 能力 | 状态 | 说明 |
|---|---|---|
| MTool ManualTransFile.json 读取/输出 | ✅ | 保持扁平 `{原文: 译文}` 格式与 `_mtool_meta`；输出剔除跳过项 |
| Unity 乱码跳过模式 | ✅ | `_mtool_meta.engine == "unity"` 或特征码计数 |
| 跳过规则（数字/URL/路径/邮箱/占位符/标识符/全大写缩写/Unity 扩展等） | ✅ | 已移植主要规则，忽略测试保留文本 |
| 占位符保护与还原（含全角/半角括号变体、缺失换行补齐、字面标记冲突处理） | ✅ | 见 `text.rs` 与单元测试 |
| 引擎：谷歌/必应/MyMemory/百度/有道/DeepL/Azure/腾讯/阿里/IBM Watson/OpenAI 兼容/Gemini/Ollama | ✅ | 共 13 种，密钥/模型/Base URL/代理池可在「引擎配置」页设置 |
| LLM 系统提示、滚动上下文、术语注入、关闭思考模式字段 | ✅ | 系统提示词按语言方向拼接，逐字节稳定，利于前缀缓存 |
| 批量翻译（编号输出解析与降级逐条） | ✅ | `batch.rs` + `runner.rs::run_batch` |
| 并发、重试退避、429 分类、暂停/继续/取消 | ✅ | `JobControl` + `AtomicBool`/`Notify` |
| 断点续译与持久化翻译缓存（污染条目清理） | ✅ | 进度文件与缓存均为 JSON |
| 费用预估（字符→token 粗估 + 模型价格表） | ✅ | 启动前在「读取统计」展示预估费用 |
| 译文质量检测（换行丢失/过短/拒绝模式/占位符丢失/未译残留） | ✅ | `detect_issues` + 「质量检测」页展示问题列表 |
| 译文质量评分（`_assess_quality`） | ✅ | `quality.rs::assess_quality`，精修筛选与界面共用 |
| LLM 精修阶段（低分筛选、单条/批量、上下文参考、采纳校验、降级重试） | ✅ | `refine.rs` + `runner.rs::run_refine_phase`；独立精修 LLM 配置或回退主引擎 |
| 双引擎 A/B 奇偶分片并行 | ✅ | 独立引擎 B 配置/并发/批量，进度上报 A/B 各自成功与失败数 |
| Embedding 智能免翻（Ollama /api/embeddings + 样本余弦相似度） | ✅ | `embed_skip.rs`；开关/地址/模型/阈值可在界面配置 |
| 术语表 | ✅ | `原文=译文` 行格式，按文本匹配注入 |
| 测试连接 | ✅ | 引擎配置页按钮，20 秒超时提示 |
| 密钥 DPAPI 加密 | ✅ | Windows `CryptProtectData`，`enc:`+base64 存储；兼容读取旧明文 |
| 插件系统（原版动态加载 Python 插件） | ✅（全部 Rust 化） | 原 Python 插件已全部重写进 `crates/mtool-plugins` 并编译为 4 个原生 exe：示例引擎（stdin/stdout JSON）、文本提取（Unity/RPG Maker，9 种导出）、内嵌汉化与 XUnity（RPG 写回/备份恢复、BepInEx 部署、译文注入、启动、junction）、万能本地化（Unity/RPGMV/JSON/CSV/TXT/Krkr + XP3）。主界面「工具箱」页直接调用库函数，插件目录通过 `plugin.json` 清单统一发现并在引擎下拉框提供「插件: 名称」 |
| 语义校准（embedding 源译相似度扫描） | ✅ | `semantic.rs`：汉字简化映射预筛 + Ollama Embedding（0.75×余弦 + 0.25×汉字匹配度）；仅报告 0.40 ≤ 相似度 < 阈值（默认 0.75）；质量页可手动扫描，工作台开启后翻译流程自动执行并将疑似条目强制送精修 |
| Prompt Cache 身份/预热/统计 | ✅ | `prompt.rs` + `engine/openai.rs`：同一任务 A/B 共享 `prompt_cache_key`/`X-Session-ID`（DeepSeek/TokenHub），64-token 前缀对齐标定（探针 + 对齐填充池），翻译前自动预热，引擎页「缓存预热」手动按钮；`CacheStats` 实时命中率/读写 tokens 汇总到进度与完成汇总 |
| Ollama 模型预热 | ✅ | 任务前 `/api/chat` 设置 `keep_alive=5m`、`num_predict=1` |
| WebHook 通知（generic / 钉钉 / 企业微信） | ✅ | `webhook.rs`；任务结束按配置 URL 与类型 POST 通知，失败仅告警不中断 |
| 检查更新 | ✅ | `update.rs`：GitHub Releases API + 版本号比较；设置页展示最新版本/发布说明并可打开浏览器 |
| 配置导入/导出（脱敏） | ✅ | 导出时 API Key 替换为 `***`；导入时 `***` 自动保留当前密钥 |
| 打包发布 | ✅ | `packaging/make_release.ps1`：构建 exe → 打包含插件模板/文档/安装脚本的 zip 到 `Release\`；exe 同步复制到 `Release\mtool-translator.exe` |

## 5. 安全性上的改进与注意点

- **不再把密钥放进程目录**：配置位于 `%APPDATA%\MTool-Translator\config.json`，不会被误提交到仓库。Windows 下 `engine.api_key`、`engine_b.api_key`、`refine_llm_api_key` 保存前用 DPAPI（`CryptProtectData`）加密并加 `enc:` 前缀，仅当前 Windows 用户可解密；旧版明文配置可直接读取。
- **恢复 TLS 校验**：Rust 版使用 `rustls-tls`（默认校验证书），去掉了 Python 版全局 `CERT_NONE` 的做法；仅允许用户显式配置代理池 URL。
- **错误日志不打印密钥**：引擎错误只保留状态码与响应片段（截断 300 字符），日志仅展示译文片段。
- **历史提交中的 `auto_config.json` 仍需轮换密钥**（与原分析一致，与本次重构无关）。

## 6. 构建与运行

前置：Rust 工具链（`rustup` 已安装 `nightly`，`rust-toolchain.toml` 会自动选中）、Windows MSVC 构建工具与 Windows SDK。

```powershell
# 调试构建
cargo build

# 直接运行
cargo run

# 运行核心、编排与插件单元测试
cargo test -p mtool-core -p mtool-app -p mtool-plugins

# 发布构建（主程序 + 工作区全部 Rust 插件 exe）
cargo build --release --workspace

# 打包发布（复制主程序与 4 个插件 exe、清单、XUnity 模板到 Release\ 并生成 zip 绿色包）
pwsh -File packaging\make_release.ps1 -SkipBuild
```

> 说明：gpui-kit 1.0.0 依赖的 `gpui-pre-macros` 使用了 nightly 才稳定的标准库 API，所以当前 stable 1.98 无法编译；`rust-toolchain.toml` 固定了 `nightly`。若后续 stable 1.100+ 可用，可改回 stable 并删除该文件。

## 7. 界面说明

- **整体布局（v2.3 极光工作台视觉重设计）**：渐变画布背景 + 232px 悬浮圆角侧边栏（渐变品牌标识、分组导航高亮、底部发光引擎状态卡）；顶栏 26px 大标题 + 眉标 + 引擎/运行状态胶囊 + 浅色/深色切换按钮（自动保存）；工作台顶部为「本地化流水线」极光横幅（语言方向 → 翻译引擎 → 智能增强 → 输出文件四阶段芯片），下方「左侧配置 + 右侧 342px 驾驶舱」：任务卡含 44px 进度百分比、进度条、2×2 半透明玻璃统计磁贴、A/B 与 Prompt Cache 信息、上次任务摘要；日志卡为深色终端风格（红黄绿窗口点、可点击清空胶囊、内嵌 MiSans 字体）。卡片统一 16px 圆角、图标磁贴标题头、内嵌面板与柔和投影；引擎页、术语表页、质量页（双行动卡 + 双结果列表）与设置页（双栏布局）均采用同一视觉语言，浅色/深色两套完整配色。
- **工作台**：选择/输入 JSON 路径 → 读取统计（总数、已译、待译、跳过、字符数、跳过模式、预估费用）；选择语言与引擎；设置并发/重试/分段/批量翻译及占位符保护、缓存、断点续译；开始/暂停/继续/停止；进度条与速率/ETA/失败数/缓存命中/字符/用时；运行日志（最多保留 400 行显示、2000 行缓冲）。
- **引擎配置**：切换引擎自动载入默认 Base URL/模型/推荐并发；填写 API Key、API ID、模型、Base URL、可选邮箱、超时、CF Worker 代理池；「测试连接」发送 `Hello, world!` 验证；「缓存预热」对 Ollama 预加载模型或对 DeepSeek/TokenHub 预热 Prompt Cache；引擎下拉框末尾追加原生命令插件引擎「插件: 名称」。
- **术语表**：多行编辑器，实时统计解析条目数。
- **质量检测**：对当前输入文件执行 `detect_issues`，展示问题总数与逐条「原因 / 原文 / 译文」；「语义校准扫描」按钮对已译条目做汉字预检 + Embedding 相似度扫描，按相似度升序列出疑似误译/未译条目。
- **高级流程**（工作台内）：双引擎 A/B 开关与引擎 B 端点/并发/批量；LLM 精修开关、阈值、并发、独立 LLM 配置与提示词；Embedding 免翻开关、Ollama 地址、模型与阈值。运行进度显示 A/B 统计与 Prompt Cache 命中率/读写 tokens。
- **工具箱**：选择/填写游戏根目录与可选译文 JSON，一键调用 Rust 原生插件：识别引擎（Unity/RPG Maker 与万能本地化候选评分）、文本提取、万能提取（生成 `_mtool_output/universal_template.json`）、RPG 内嵌汉化、恢复备份、万能写回、部署 XUnity 并注入、启动游戏；底部深色终端风格输出面板显示进度与结果日志。
- **设置**：深色/浅色模式（顶栏切换按钮与设置页开关均自动保存）、输出后缀；语义校准开关/Ollama 地址/模型/阈值；WebHook URL 与类型；配置脱敏导出与导入；检查更新与打开发布页；插件列表（Rust 原生命令插件）及刷新；存储位置与版本信息。

## 8. 原生插件（全部 Rust 化）

原 `plugins/` 下的 Python 插件（`example_plugin.py`、`extract_unity_rpgmaker.py`、`embed_rpgmaker_xunity.py`、`MTool_GameLocalization_EXE_clean/` 及 `插件.7z` 旧包）已全部移除，统一重构为 `crates/mtool-plugins` 库与 4 个原生 exe，并由 `plugins/<目录>/plugin.json` 清单发现：

| 插件 | 可执行文件 | 能力 |
|---|---|---|
| 示例插件引擎 | `mtool-plugin-example.exe` | stdin 一行 JSON `{"action":"translate","text":"..."}` → stdout `{"translation":"【示例译文】..."}`；支持 ping |
| Unity / RPG Maker 文本提取 | `mtool-plugin-extract.exe` | 自动检测 Unity/RPG Maker MV/MZ；RPG 事件指令与数据库字段；Unity StreamingAssets/Resources/资产长度前缀/深度扫描；9 种导出格式 + meta |
| 内嵌汉化与 XUnity 注入 | `mtool-plugin-embed.exe` | RPG Maker JSON 递归写回（字段黑名单、`_data_backup` 备份/恢复、分行字典）；XUnity 模板部署、`_ManualTranslations.txt`（UTF-8 BOM）注入、启动游戏、非 ASCII 路径 junction 兼容入口 |
| 万能本地化与 XP3 | `mtool-plugin-localizer.exe` | 引擎探测与提取/写回：Unity（文本文件 + 长度前缀 + UTF-8/UTF-16 run + Managed DLL `#US` 堆 + 资源前缀等长覆写）、RPGMV、JSON、CSV、TXT、Krkr_Reg（`.ks/.tjs` + 未加密 XP3 解包扫描与重新打包） |

- 插件目录查找顺序：环境变量 `MTOOL_PLUGIN_DIR` → exe 同级 `plugins/` → exe 上级 `plugins/` → 当前目录 `plugins/` → 仓库根 `plugins/`；也支持根级 `*.plugin.json`。命令名优先在插件目录、主程序同级及其 `plugins/` 下解析。
- `kind = "engine"`：进程启动后从 stdin 读取一行 JSON `{"action":"translate","text":"...","source_lang":"ja","target_lang":"zh-CN"}`，向 stdout 输出 `{"translation":"..."}`（或 `{"error":"..."}`）。
- `kind = "tool"`：按 CLI 参数执行并返回输出摘要；主界面的「工具箱」页则直接调用库函数（后台线程），无需经过子进程。
- 能力范围说明：原 Python 万能本地化依赖的外部后端 UnityPy / AssetRipper / pylivemaker，以及第三方 SExtractor 的 38 个引擎脚本未迁移；Rust 版以内置的 Unity/RPGMV/JSON/CSV/TXT/Krkr_Reg 引擎与纯 Rust XP3 实现替代，覆盖未加密 XP3，遇到加密档会明确报错。
- 兼容性：扫描器仍可识别用户自行放入的旧版 `.py` 插件并标记「旧版 Python」，但不再随包分发。

## 9. 已知差距 / 后续路线

1. 万能本地化未移植 UnityPy / AssetRipper / pylivemaker 外部后端及 SExtractor 第三方引擎脚本（Rust 版内置 6 个引擎 + XP3 未加密档），复杂 Unity 资源包仍需外部工具预处理。
2. Windows 可执行文件图标/版本资源（manifest / rc.exe）尚未嵌入；以随包 manifest 与安装脚本替代。
3. 暂停/断点续译的界面自动化集成测试可继续补充；安装包（MSI/Inno Setup）可作为后续增强，目前提供 zip 绿色包 + `install.ps1`。

## 10. 实测修复记录（v2.1.0 GUI 回归）

使用真实桌面窗口（PowerShell + Win32 键鼠事件 + 截图）对发布版进行实测，测试文本为 `Daily Lives of My Countryside v0.3.51 (PC) (Vanilla).json`（44453 条，待译 33815，跳过 10638，126.25 万字符）：

- **停止任务立即响应**：`runner.rs` 中将单条/批量翻译请求与重试退避接入 `tokio::select!` 取消信号；`JobControl::cancelled()` 增加 50ms 超时兜底，修复取消信号在检查标志与注册等待之间的丢失唤醒竞态。实测点击「停止」后界面约 1 秒内结束并保存断点进度。
- **停止后状态/进度显示**：取消时不再把进度强行补满为 100%，顶栏显示橙色「已停止」，任务摘要显示「输出：（已停止，未写出）」，仅保留已完成条数与进度文件。
- **引擎配置页结果反馈**：新增 `engine_msg`，点击「测试连接」「缓存预热」后在引擎主视觉卡内直接展示进行中/成功/失败/已跳过提示，不再只写工作台日志；对不支持 Prompt Cache 的引擎显示中性的「缓存预热已跳过」。
- **4 万条文本加载加速**：`mtool-core/src/text.rs` 与 `document.rs` 将逐条筛选热路径中的正则改为 `LazyLock` 静态缓存（并修正一条此前静默编译失败的包裹符号正则）。修复前完整文件启动到开始翻译约需 31 秒，修复后数秒内即进入翻译并产生进度。
- **状态文案顺序**：调整 runner 阶段事件顺序，修复翻译过程中进度区一直显示「缓存预热：缓存预热中...」的问题，现在显示「翻译：待翻译 N 条」。
- **暂停/继续 / 样本端到端验证**：暂停后完成数保持不变，继续后恢复增长；6 条英文样本通过 MyMemory 引擎 2.1 秒完成 6/6，成功写出 `sample_subset.translated.json`。
- **新增回归测试**：`cancel_interrupts_inflight_request_and_skips_output` 用挂起的 mock 引擎验证请求进行中取消可在 1.5 秒内收到 `Finished`、`output_path` 为空且不写出输出文件。
- **环境说明**：Google 免费接口在本机网络返回 HTTP 429；MyMemory 免费额度在连续实测后返回当日配额用尽（HTTP 429），属于外部服务限制。测试过程中生成的断点进度文件已清理，原始测试 JSON 未被修改。