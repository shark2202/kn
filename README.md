# kn

一个独立的 **OKF v0.3** 知识库引擎（Rust）：`init` → `ingest` → `lint` → `query` → `graph`。

由对 [`GoogleCloudPlatform/knowledge-compiler`](https://github.com/GoogleCloudPlatform/knowledge-compiler)（v1.3.2，commit `8d6e9e0`）的深度调研而来，**clean-room 重写**了它那套确定性判据，并把验收结论与上游逐字段对拍。

| 文档 | 内容 |
| :--- | :--- |
| [`spec/`](spec/README.md) | **需求-设计链**（26 条需求 ↔ 设计符号 ↔ 测试，机检） |
| [`docs/research.md`](docs/research.md) | 上游调研：仓库解剖、设计内核、我实测到的弱点 |
| [`docs/design.md`](docs/design.md) | 实现设计：模块、契约、决策记录、已知边界 |
| [`docs/parity.md`](docs/parity.md) | 与上游 `vault-lint` 的对拍：历史实测 + 现在怎么复跑 |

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

## 构建与快速开始

需要 Rust ≥ 1.75。依赖只有两个 crate：`sha2`、`regex`（无 YAML crate —— 见 `docs/design.md` D7）。

```bash
cd kn
cargo build --release            # 产物 target/release/kn
cargo test                       # 64 个测试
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

## 退出码（契约）

| 码 | 含义 |
| :--- | :--- |
| `0` | 通过 / 健康 |
| `1` | 有发现（`lint` 不健康，`--strict` 下有告警；`query` 无命中） |
| `2` | 用法错误或 I/O 错误（找不到 vault、源文件类型不支持） |

## 测试

```bash
cargo test                          # 33 lib + 11 engine + 15 lint + 4 parity + 1 traceability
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
| `tests/traceability.rs` | 需求 → 设计 → 测试的链没有断 |

## 目录

```
kn/
├── src/            引擎 9 个模块（yaml/spec/vault/lint/query/ingest/scaffold/graph/json）
│   └── bin/trace.rs   需求-设计链门禁
├── tests/          Rust 测试 + 两个 fixture（green-vault / broken-vault）
├── spec/           需求-设计链（唯一的需求事实源）
└── docs/           调研 / 设计 / 对拍
```

## 已知边界

不实现：会话蒸馏、就地修正（`--fix`）、团队分享、Office/PDF 抽取、常驻服务、3D 渲染。
不检查：漂移合成、未链接提及、缩进式代码块内的链接。
详见 [`docs/design.md`](docs/design.md) §7 与 [`docs/parity.md`](docs/parity.md) §5。

## License

**MIT**（见 [`LICENSE`](LICENSE)）。仓库内全部内容均为本项目编写：源码、测试、`spec/`、`docs/`，
以及两个 fixture（`tests/fixtures/green-vault`、`tests/fixtures/broken-vault`）。

先前版本曾包含来自 `GoogleCloudPlatform/knowledge-compiler`（Apache-2.0，Google LLC）的样例库与
报告快照，因本仓库不持有其版权、无法将其改为 MIT，**已全部移除**；代价是对拍不再离线可复现
（需要 `KN_UPSTREAM` 指向一份上游 clone），详见 [`docs/parity.md`](docs/parity.md) 的状态变更说明。
