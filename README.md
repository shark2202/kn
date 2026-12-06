# kn

一个独立的 **OKF v0.3** 知识库引擎（Rust）：`init` → `ingest` → `lint` → `query` → `graph`。

由对 [`GoogleCloudPlatform/knowledge-compiler`](https://github.com/GoogleCloudPlatform/knowledge-compiler)（v1.3.2，commit `8d6e9e0`）的深度调研而来，**clean-room 重写**了它那套确定性判据，并把验收结论与上游逐字段对拍。

| 文档 | 内容 |
| :--- | :--- |
| [`spec/`](spec/README.md) | **需求-设计链**（26 条需求 ↔ 设计符号 ↔ 测试，机检） |
| [`docs/research.md`](docs/research.md) | 上游调研：仓库解剖、设计内核、我实测到的弱点 |
| [`docs/design.md`](docs/design.md) | 实现设计：模块、契约、决策记录、已知边界 |
| [`docs/parity.md`](docs/parity.md) | 与上游 `vault-lint` 的对拍：历史实测 + 现在怎么复跑 |
| [`docs/agent-surface.md`](docs/agent-surface.md) | 面向 agent 的 MCP / CLI / skill 设计（v0.2.0 已全部落地，见 FR-19 / FR-20） |

## 它是什么

把「AI agent 维护的 Markdown 知识库」里最容易腐坏的几处变成**可机检的判据**：

| 判据 | 信号 | 为什么重要 |
| :--- | :--- | :--- |
| 链接不断 | `broken_links` + `wanted_pages` | 断链让笔记从图上消失，且不会有人发现 |
| 孤儿/未索引 | `orphan_notes` + `missing_from_index` | 写了但没人（和 agent）能找到 = 没写 |
| 类型与引用合规 | `conformance_errors` + `dangling_footnotes` | 脚注指向不存在的证据是最常见的假引用 |
| 验证没失效 | `trust_tier_counts`（`verified[].at >= generated.at`） | 内容重新生成后，旧验收自动作废 |
| 该过期的过期 | `stale_notes`（解析不了 = 过期） | fail-closed：无法判定时宁可误报 |
| 矛盾是显式的 | `epistemic_edge_counts`（`x-kc-contradicts` 等） | 五类认识论边，而非只有「相关」 |

## 面向 agent 的接口

**当前（已实现）**：

- **CLI**：`init` / `ingest` / `lint` / `query` / `graph`；`--json` 字段稳定；退出码 `0/1/2`。
- **编译契约**：agent 按 `spec/04-interfaces.md` §2 的 C1–C6 写 `wiki/`；引擎只提供判据，不提供生成器。

**计划（设计稿，未实现）**：

- **MCP**：`kn-mcp`（stdio）+ `kn mcp` 代理；工具面 `kn_lint` / `kn_query` / `kn_graph` / `kn_ingest` / `kn_init`。
- **Skill**：`kn skill list/get/read` 与 MCP `skill_list/get/read`；只读分发，agent 自己决定存哪。

详见 [`docs/agent-surface.md`](docs/agent-surface.md)。

**边界**：`kn` 不假设 agent 宿主、不自动安装 skill、不写 agent 目录；MCP 走 stdio，不违反离线约束。

## 构建与快速开始

需要 Rust ≥ 1.75。依赖只有两个 crate：`sha2`、`regex`（无 YAML crate —— 见 `docs/design.md` D7）。

```bash
cd kn
cargo build --release            # 产物 target/release/{kn,kn-mcp}
cargo test                       # 97 个测试
cargo run --bin trace -- --check # 需求-设计链门禁

# 1) 建库（幂等，已存在的文件不动）
target/release/kn init ~/KnowledgeVault

# 2) 把证据抽进 raw/（SHA-256 去重，支持 .md/.txt/.html）
target/release/kn ingest ~/Downloads/architecture-brief.md --vault ~/KnowledgeVault

# 3) 让 agent 把 raw/ 编译成 wiki/（判断型，契约见 spec/04-interfaces.md §2）

# 4) 验收
target/release/kn lint  --vault ~/KnowledgeVault --strict
target/release/kn query "partition pruning" --vault ~/KnowledgeVault
target/release/kn graph --vault ~/KnowledgeVault --out graph.html   # 单文件、零外部请求
```

仓库自带两个小库（都是本仓库编写的，MIT）：`tests/fixtures/green-vault`（健康）与
`tests/fixtures/broken-vault`（每类缺陷各一处）。

```
$ kn lint --vault tests/fixtures/green-vault
healthy · 8 md files · 3 wiki notes · okf 0.3

trust tiers: human-reviewed=1, machine-confirmed=0, unverified=2
epistemic edges: COMPLEMENTS=1, CONTRADICTS=0, CORROBORATES=0, EXTENDS=0, SUPERSEDES=0

$ kn query "partition pruning" --vault tests/fixtures/green-vault --limit 2
  6.481  Partition Pruning
         wiki/concepts/Partition Pruning.md
         Filtering on the partitioning column lets the engine skip partitions it cannot match.[^brief]
  1.637  BigQuery
         wiki/entities/BigQuery.md

$ kn lint --vault tests/fixtures/broken-vault --strict; echo "exit=$?"
FINDINGS · 11 md files · 7 wiki notes · okf 0.3
... covered: broken links, table pipes, missing frontmatter, schema, dangling footnotes,
    stale, stale verifications, orphans, index coverage
exit=1
```

## 接入面：MCP 与 skill

**MCP**（`kn-mcp`，stdio JSON-RPC 2.0，不开端口）：

```bash
kn mcp                        # 代理到 kn-mcp（KN_MCP_BIN → 同目录 → PATH）
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}' | kn-mcp
```

8 个工具：`kn_lint` `kn_query` `kn_graph` `kn_ingest` `kn_init` `skill_list` `skill_get` `skill_read`。
**同源**：同一操作经 CLI 与 MCP 返回逐字节相同的 JSON（两边调用同一个函数，测试钉住）。
写工具在 `--root` 下受限，越界以 `KN-SEC-001` 拒绝。

**内置手册（NFR-10）**——不需要另附操作手册：

```bash
kn --help                  # 列出全部命令
kn lint --help             # 单个命令的细节；只打印，不执行
kn help skill get          # 与 kn skill get --help 同一页
```

agent 面向的手册就是内嵌 skill 本身：`kn skill list` → `kn skill get <name>`。

**skill**（5 个，编译期嵌入二进制，全程中文，只读分发、不写盘、不安装、不执行）：

```bash
kn skill list                 # kn-ingest / kn-lint / kn-query / kn-compile-wiki / kn-graph
kn skill get kn-compile-wiki  # SKILL.md 正文（C1–C6 编译契约）
kn skill read kn-lint references/signals.md
```

诊断码：`KN-SKILL-001`（未知 skill）/ `002`（未知文件）/ `003`（requires 不满足），均退出 `2`。
skill 调用**零写入**，内容里的脚本块原样返回、不执行。

## 退出码（契约）

| 码 | 含义 |
| :--- | :--- |
| `0` | 通过 / 健康 |
| `1` | 有发现（`lint` 不健康，`--strict` 下有告警；`query` 无命中） |
| `2` | 用法错误或 I/O 错误（找不到 vault、源文件类型不支持） |

## 测试

```bash
cargo test                          # 97 个：lib 42 + engine 13 + lint 15 + mcp 8 + skill 8 + help 5 + self_contained 3 + parity 2 + traceability 1
KN_UPSTREAM=/path/to/knowledge-compiler cargo test --test parity -- --nocapture
                                    # 实跑上游引擎对拍（不设则跳过：无 clone 即无对拍证据）
```

五组测试的分工：

| 文件 | 钉住什么 |
| :--- | :--- |
| `src/**` 内的 `#[cfg(test)]` | 语义单元：YAML 子集、信任分层、过期、路径解析、JSON 读写 |
| `tests/lint.rs` | 红库逐类缺陷必报（绿库只证明不误报，红库才证明能报） |
| `tests/engine.rs` | 端到端 + 退出码契约（0/1/2） |
| `tests/parity.rs` | `not_implemented` 的自我一致性（离线）+ 与上游逐字段一致（需 clone） |
| `tests/mcp.rs` | MCP 协议形状、CLI/MCP 同源、写工具 confinement |
| `tests/skill.rs` | skill 只读、确定、断网可用、稳定诊断码 |
| `tests/help.rs` | 内置手册：每个命令都有页，且解释命令不执行命令 |
| `tests/self_contained.rs` | 单一产物：空 $HOME 可用、文档无跨仓库指引、无仓库外依赖 |
| `tests/traceability.rs` | 需求 → 设计 → 测试的链没有断 |

## 目录

```
kn/
├── src/            引擎 12 个模块（yaml/spec/vault/lint/query/ingest/scaffold/graph/json/hash/skill/mcp）
│   └── bin/        kn-mcp（stdio MCP 服务）· trace（需求-设计链门禁）
├── skills/         5 个内嵌 skill（中文）：ingest / lint / query / compile-wiki / graph
├── tests/          Rust 测试 + 两个 fixture（green-vault / broken-vault）
├── spec/           需求-设计链（唯一的需求事实源）
└── docs/           调研 / 设计 / 对拍 / agent 接口
```

## 已知边界

不实现：会话蒸馏、就地修正（`--fix`）、团队分享、Office/PDF 抽取、常驻服务、3D 渲染、形式化建模（OWL/SHACL/推理）。
不检查：漂移合成、未链接提及、缩进式代码块内的链接。
详见 [`docs/design.md`](docs/design.md) §7 与 [`docs/parity.md`](docs/parity.md) §5。

## 单一产物（NFR-09）

`kn` 是一个**自足**的产物：一个仓库、两个二进制（`kn`、`kn-mcp`）、零外部服务。

- **运行时不读本仓库以外的东西**：不改 `$HOME`、不读其他项目的目录、不连网络（MCP 走 stdio）。
- **文档不依赖其他产品的文档**：本仓库的契约、设计、验收判据都在本仓库里；读者不需要先读另一个仓库才能上手。
- 与其他工具协作（谁调用谁、怎么编排）是**调用方的事**，不在本仓库的契约内——本仓库不为它提供桥、也不承诺版本对齐。

这条不是洁癖：跨仓引用会漂移，而漂移时没有任何判据会变红。它由 `tests/self_contained.rs` 钉住。

## License

**MIT**（见 [`LICENSE`](LICENSE)）。仓库内全部内容均为本项目编写：源码、测试、`spec/`、`docs/`，
以及两个 fixture（`tests/fixtures/green-vault`、`tests/fixtures/broken-vault`）。

先前版本曾包含来自 `GoogleCloudPlatform/knowledge-compiler`（Apache-2.0，Google LLC）的样例库与
报告快照，因本仓库不持有其版权、无法将其改为 MIT，**已全部移除**；代价是对拍不再离线可复现
（需要 `KN_UPSTREAM` 指向一份上游 clone），详见 [`docs/parity.md`](docs/parity.md) 的状态变更说明。
