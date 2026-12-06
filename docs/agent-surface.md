# Agent Surface：MCP / CLI / Skill（设计稿）

> 状态：**已实现**（v0.2.0）。CLI + `--json` + 退出码 + C1–C6 编译契约自 v0.1.0 起存在；
> `kn-mcp`（8 个工具）与 `kn skill list/get/read`（5 个内嵌 skill）在 v0.2.0 落地，
> 分别由 **FR-19** 与 **FR-20** 约束，逐条验收见 `spec/04-interfaces.md` §13 与 `spec/05-traceability.md`。
>
> 跨工具设计见 `onto` 仓库的 `10-agent-surface.md`；本文只写 `kn` 的差异、落地边界与验收判据。

---

## 一、当前已实现

| 面 | 内容 | 证据 |
| :--- | :--- | :--- |
| **CLI** | `init` / `ingest` / `lint` / `query` / `graph` | `src/main.rs` 子命令表 |
| **JSON** | `init` / `ingest` / `lint` / `query` 的 `--json`；字段稳定 | `spec/04-interfaces.md` §1 |
| **退出码** | `0` 通过 / `1` 有发现 / `2` 用法或 I/O 错误 | `spec/04-interfaces.md` §1 |
| **编译契约** | C1–C6；agent 写 `wiki/`，引擎只提供判据 | `spec/04-interfaces.md` §2 |
| **不提供** | MCP、skill、hook、常驻服务、网络协议 | `spec/04-interfaces.md` 开头 |

`kn` 的定位没有变：**确定性归引擎，判断归 agent，流程归宿主**。本文只增加「怎么把判断所需的说明书交给 agent」这一层。

---

## 二、三条原则

1. **三面一源**：CLI、MCP、skill registry 共用同一份内容、同一哈希、同一诊断。
2. **Skill 只读分发**：工具只返回内容与元数据，不写盘、不安装、不执行。
3. **存储由 agent 决定**：放上下文、写自己的目录、存记忆、按 hash 缓存，都是 agent 的选择。

这三条与 `onto/10` 一致；`kn` 的差异在工具面与现有契约。

---

## 三、CLI 面

### 3.1 已有命令

```bash
kn init   <path> [--title T] [--json]
kn ingest <target> [--vault V] [--force] [--json]
kn lint   [--vault V] [--strict] [--json]
kn query  <text>   [--vault V] [--limit N] [--json]
kn graph  [--vault V] [--out FILE.html]
```

### 3.2 计划新增

```bash
kn skill list [--json] [--tool kn] [--tag <t>]
kn skill get  <name> [@version] [--json]
kn skill read <name> <path> [--json]
```

| 命令 | 返回 | 是否写盘 |
| :--- | :--- | :--- |
| `skill list` | 元数据数组：name、description、version、triggers、sha256 | 否 |
| `skill get` | `SKILL.md` 正文 + 文件索引 + sha256 | 否 |
| `skill read` | 单个参考文件正文 + sha256 | 否 |

退出码沿用 `0/1/2`；skill 错误（未知 skill / 未知文件 / 版本不满足）用 `2` + 稳定诊断码，不新增退出码。

---

## 四、MCP 面

### 4.1 二进制与代理

| 项 | 设计 |
| :--- | :--- |
| 服务端 | `kn-mcp`（stdio，不监听网络） |
| 代理 | `kn mcp` 按 `KN_MCP_BIN` → 与 `kn` 同目录 → `PATH` 顺序查找 `kn-mcp` |
| 分发 | `kn` 与 `kn-mcp` 必须同目录；只装一个时明确报错，不静默降级 |

### 4.2 工具面

| 工具 | 参数 | 返回 | 写 |
| :--- | :--- | :--- | :--- |
| `kn_lint` | `vault`、`strict?` | `lint --json` 的报告 | 否 |
| `kn_query` | `text`、`vault?`、`limit?` | 命中数组 + 退出码语义 | 否 |
| `kn_graph` | `vault?`、`out` | 产物路径 + 哈希 | 是（仅 `out`，限 `--root`） |
| `kn_ingest` | `target`、`vault?`、`force?` | 落盘路径 + 去重结果 | 是（`raw/`，默认不 `--force`） |
| `kn_init` | `path`、`title?` | 脚手架结果 | 是（仅新目录） |
| `skill_list` | `tool?`、`tag?` | 元数据数组 | 否 |
| `skill_get` | `name`、`version?` | `SKILL.md` + 文件索引 + sha256 | 否 |
| `skill_read` | `name`、`path` | 单个参考文件 + sha256 | 否 |

**同源要求**：同一命令经 CLI 与 MCP 必须得到**同一 JSON、同一诊断集合、同一退出码语义**。任一入口不得有另一入口没有的检查。

### 4.3 安全

- 默认离线；MCP 走 stdio，不监听端口。
- 写工具（`kn_graph` / `kn_ingest` / `kn_init`）必须限制在 `--root` 内；越界报 `ONTO-SEC-001` 同款语义（`kn` 用 `KN-SEC-*`）。
- `kn_ingest` 默认不 `--force`；重复摄入只报告去重，不覆盖。
- 不执行 skill 内容；不读取 agent 目录。

---

## 五、Skill 面

### 5.1 格式

```text
skills/<name>/
  SKILL.md              ← frontmatter + 使用说明
  references/           ← 按需读取的细节（可选）
  manifest.json         ← 构建生成
```

`SKILL.md` frontmatter：

| 字段 | 必填 | 含义 |
| :--- | :--- | :--- |
| `name` | ✅ | 唯一名，与目录名一致 |
| `description` | ✅ | 一句话说明 |
| `version` | ✅ | 语义化版本 |
| `tool` | ✅ | `kn` |
| `applies_to` | ✅ | 适用场景 |
| `triggers` | ✅ | 触发词 |
| `requires` | 可选 | 最低工具版本 |
| `references` | 可选 | 参考文件列表 |

### 5.2 首批 skill

| skill | 内容 |
| :--- | :--- |
| `kn-ingest` | 摄入、SHA-256 去重、`raw/` 只进不改 |
| `kn-lint` | 六组信号、两条健康线、退出码、`not_implemented` |
| `kn-query` | BM25、排序、空结果退出 1 |
| `kn-compile-wiki` | C1–C6、不得写 `verified`、索引与互链 |
| `kn-graph` | 单文件、零外部请求、节点/边口径 |

### 5.3 只读分发

- 工具不写 `~/.claude`、不写 `.claude/skills`、不写 agent memory。
- agent 自己决定：放上下文 / 写自己的目录 / 存记忆 / 按 `sha256` 缓存。
- 可选 `kn skill export <name> --out <dir>` 是**用户动作**，不是自动安装。
- 默认只读内嵌 skill；外部 skill 需 `--allow-external` + sha256 白名单。

---

## 六、边界不变量

| 不变量 | 内容 | 裁判 |
| :--- | :--- | :--- |
| **CLI `--json`** | 字段名、类型、顺序、可空性；无时间戳/绝对路径 | JSON 解析 + golden 文件 + 与上游对拍 |
| **退出码** | `0/1/2` 的语义固定 | `tests/engine.rs::cli_lint_exit_codes` |
| **OKF v0.3** | 信任分层、过期、认识论边、bundle 布局 | 上游 `vault-lint --json` 逐字段对拍 |
| **确定性** | 同输入同输出；无随机 ID/时间戳 | golden + 重复运行 |
| **只读 skill** | 调用前后目录 mtime/哈希不变 | 零写入测试 |
| **同源** | CLI/MCP 同一 JSON、同一诊断 | 同源对照测试 |

**规范是不变量，实现是变量**：换模块、换序列化代码、换进程模型，上述不变量必须仍成立。

---

## 七、验收判据

| ID | 前置 | 操作 | 期望证据 |
| :--- | :--- | :--- | :--- |
| :--- | :--- | :--- | :--- |
| SK-01 | 同一份内嵌 skill registry | `kn skill list --json` 与 MCP `skill_list` | 集合、顺序、字段一致 |
| SK-02 | 指定 skill | CLI `skill get` 与 MCP `skill_get` | 正文逐字节一致；sha256 一致 |
| SK-03 | 不存在的 skill / 文件 / 不满足的 `requires` | 依次调用 | 稳定诊断码；不崩溃 |
| SK-04 | 任意 skill 调用 | 调用前后目录快照 | mtime/哈希不变；零写入 |
| SK-05 | 断网环境 | `skill list/get/read` | 全部成功；无网络请求 |
| SK-06 | 含多个 references 的 skill | `list` / `get` / `read` | 渐进披露；payload 符合上限 |
| SK-07 | 同一 skill 两个版本 | 版本钉选 + 不满足 `requires` | 返回对应版本；不满足时报码 |
| SK-08 | 同一 skill | 连续构建/获取两次 | sha256 相同；无时间戳/绝对路径 |
| SK-09 | 含脚本示例的 skill | 调用 `skill_get` | 工具不执行内容；无子进程 |
| SK-10 | CLI 与 `kn-mcp` 同目录 | 经 CLI 与 MCP 跑 lint/query/graph | JSON 与诊断集合一致；缺二进制时报错 |

---

**落地对照**：SK-01/02/03/06/07/08 与 §三 的 skill 命令 → **FR-20**（`tests/skill.rs`、`tests/mcp.rs`）；
SK-10 与 §四 的 MCP 工具 → **FR-19**（`tests/mcp.rs`）。SK-04/05/09 分别对应
"零写入""断网可用""不执行内容"，在 FR-20 的验收判据里逐条列出。

## 八、实施顺序

| 步 | 内容 | 退出条件 |
| :--- | :--- | :--- |
| 1 | `skills/` 目录 + sha256（**改为编译期嵌入，不生成 manifest**） | SK-08 ✅ |
| 2 | `kn skill list/get/read` | SK-01、SK-02、SK-03、SK-06 ✅ |
| 3 | `kn-mcp` + `kn mcp` 代理 + 8 个工具 | SK-10 ✅ |
| 4 | 首批 5 个 skill（中文） | 内容评审通过 ✅ |
| 5 | 安全与外部 skill 白名单 | SK-04、SK-05、SK-09 ✅（白名单仍未做：目前**没有**外部 skill 入口） |

---

## 九、非目标

| 非目标 | 理由 |
| :--- | :--- |
| 常驻 HTTP 服务 | 继承 `NFR-01`；MCP 只走 stdio |
| 自动安装 skill 到宿主 | 会绑定宿主；存储由 agent 决定 |
| 执行 skill 内代码 | skill 是说明书，不是插件 |
| 远程 skill registry | 离线约束 |
| 把 `kn` 变成生成器 | 编译是判断型；引擎只提供判据 |
| 替代 `onto` 的结构化建模 | `kn` 管 Markdown 知识资产，`onto` 管类型图 |

---

## 十、与 `onto` 的关系

| 层 | `kn` | `onto` |
| :--- | :--- | :--- |
| L1/L2 | `raw/` 证据 + `wiki/` 知识资产 | `Evidence` 对象可承接 |
| L3 | 不做形式化 | 类型、关系、约束、断言 |
| 健康 | `lint` 六组信号 | `validate` / `lint` / 约束 |
| Agent 面 | CLI +（计划）MCP + skill | CLI + MCP 12 工具 +（计划）skill |

目前两边**没有自动桥**：

- `kn` 的 `sources[].id` + `raw/` SHA-256 与 `onto` 的 `Evidence(source_id, locator, excerpt_hash)` 尚未对齐；
- `kn` 的 `verified` 时间与 `onto` 的断言状态尚未映射；
- `kn` 的 `x-kc-contradicts` 与 `onto` 的 `ONTO-LINT-004` 尚未映射。

跨工具设计见 `onto` 仓库的 `09-静态与过程本体建模.md`（Q-08）与 `10-agent-surface.md`。
