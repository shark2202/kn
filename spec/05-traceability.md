# 追溯矩阵（由 `cargo run --bin trace -- --write` 生成，勿手改）

对等基线：`GoogleCloudPlatform/knowledge-compiler` v1.3.2 @ `8d6e9e0` · 规范：OKF v0.3

需求 30 条（已实现 19 · 已设计未实现 1 · 显式推迟 10）· 测试 97 个（已追溯 96）· 设计引用 62 条 · 测试引用 101 条

## 已实现（19）

| 需求 | 标题 | 来源 | 设计 | 测试 |
| :--- | :--- | :--- | :--- | :--- |
| **FR-01** | 脚手架出一个通过体检的空库 | upstream: vault-init | `src/scaffold.rs::init_vault`<br>`src/scaffold.rs::init_vault` | 3 个 |
| **FR-02** | 证据摄入与 SHA-256 去重 | upstream: vault-extract | `src/ingest.rs::ingest`<br>`src/ingest.rs::ingest`<br>`src/ingest.rs::ingest` | 6 个 |
| **FR-05** | 结构体检：六组信号 + 两条健康线 | upstream: vault-lint | `src/lint.rs::run_lint`<br>`src/lint.rs::run_lint`<br>`src/lint.rs::run_lint` | 16 个 |
| **FR-06** | 信任分层由时间戳门控 | upstream: OKF v0.3 §5.3 derive_trust_tier | `src/spec.rs::derive_trust_tier`<br>`src/spec.rs::derive_trust_tier` | 5 个 |
| **FR-07** | 过期判定 fail-closed | upstream: OKF v0.3 §5.5 / §11.2 is_stale | `src/spec.rs::is_stale`<br>`src/spec.rs::is_stale` | 3 个 |
| **FR-08** | 五类认识论边可计数 | upstream: OKF v0.3 §4.1 x-kc-* + epistemic_edge_counts | `src/lint.rs::run_lint`<br>`src/lint.rs::run_lint`<br>`src/lint.rs::run_lint` | 3 个 |
| **FR-10** | 多字段 BM25 检索（零索引文件） | upstream: vault-query | `src/query.rs::search`<br>`src/query.rs::search` | 6 个 |
| **FR-12** | 单文件交互式图导出 | upstream: vault-graph --export | `src/graph.rs::export_html`<br>`src/graph.rs::export_html` | 1 个 |
| **NFR-01** | 本地优先，零外部请求 | upstream: 离线门禁 + 本地优先声明 | `src/graph.rs::export_html`<br>`src/graph.rs::export_html` | 1 个 |
| **NFR-02** | 确定性与幂等 | upstream: 确定性 CLI 声明 | `src/scaffold.rs::init_vault`<br>`src/scaffold.rs::init_vault` | 2 个 |
| **NFR-03** | 退出码与 JSON 契约 | upstream: STABILITY.md 0/1/2 | `src/main.rs::main`<br>`src/main.rs::main` | 7 个 |
| **NFR-04** | 输入安全 | upstream: 16 KiB 上限 + 禁 anchor/alias/tag + 路径包含检查 | `src/yaml.rs::parse`<br>`src/yaml.rs::parse` | 12 个 |
| **NFR-05** | 符号链接根目录不导致静默失效 | 实测：上游在 macOS 上 2 个测试红（research.md §6.4） | `src/vault.rs::Vault`<br>`src/vault.rs::Vault` | 1 个 |
| **NFR-07** | 可审计 | upstream: log.md §9 + generated/verified 时间戳 | `src/lint.rs::check_log_headings`<br>`src/lint.rs::check_log_headings` | 2 个 |
| **NFR-08** | 跨实现对拍 | 自定：合规声明不算证据 | `tests/parity.rs::comparable`<br>`tests/parity.rs::comparable` | 2 个 |
| **FR-19** | MCP 面（stdio JSON-RPC，8 个工具，与 CLI 同源） | docs/agent-surface.md §4（本仓库设计，非上游） | `src/mcp.rs::serve`<br>`src/mcp.rs::serve`<br>`src/mcp.rs::serve`<br>`src/mcp.rs::serve`<br>`src/mcp.rs::serve`<br>`src/mcp.rs::serve` | 5 个 |
| **FR-20** | skill 只读分发（内嵌、确定、不写盘） | docs/agent-surface.md §3.2、§5（本仓库设计，非上游） | `src/skill.rs::list`<br>`src/skill.rs::list`<br>`src/skill.rs::list`<br>`src/skill.rs::list`<br>`src/skill.rs::list` | 18 个 |
| **NFR-09** | 单一产物：运行与文档都不依赖其他仓库 | 自定（用户要求：每个产品自身是单一产物，不做合并） | `tests/self_contained.rs::does_not_read_outside_its_own_tree`<br>`tests/self_contained.rs::does_not_read_outside_its_own_tree`<br>`tests/self_contained.rs::does_not_read_outside_its_own_tree` | 3 个 |
| **NFR-10** | 内置使用手册（每条命令自答，且自答不执行） | 自定（用户要求：内置手册，不要额外操作手册） | `src/main.rs::command_help`<br>`src/main.rs::command_help`<br>`src/main.rs::command_help` | 5 个 |

## 已设计未实现（1）

| 需求 | 标题 | 来源 | 设计 | 测试 |
| :--- | :--- | :--- | :--- | :--- |
| **FR-03** | 编译契约：raw → wiki 的六条硬要求 | upstream: /ingest pass1+pass2, compiler_protocol.md | `spec/04-interfaces.md::compile-contract`<br>`spec/04-interfaces.md::compile-contract` | — |

## 显式推迟（10）

| 需求 | 标题 | 来源 | 设计 | 测试 |
| :--- | :--- | :--- | :--- | :--- |
| **FR-04** | 会话蒸馏（聊天轨迹 → 笔记） | upstream: /distill-session | `spec/04-interfaces.md::compile-contract` | — |
| **FR-09** | 事实修正 tri-state（更新规范 / 重述改链接 / 历史不动） | upstream: vault-correct | `spec/04-interfaces.md::correct-contract` | — |
| **FR-11** | 跨库联邦检索 | upstream: vault-query --federated --patterns-path | `spec/04-interfaces.md::query-contract` | — |
| **FR-13** | 常驻 3D WebGL 服务 | upstream: vault-graph --serve + sidecars/vault_graph | `spec/04-interfaces.md::graph-contract` | — |
| **FR-14** | 团队 patterns 分享与拉取 | upstream: vault-sync-patterns share/pull, /vault-share, /vault-pull | `spec/04-interfaces.md::share-contract` | — |
| **FR-15** | DLP 门禁（fail-closed 扫描共享物） | upstream: vault-sanitize-check | `spec/04-interfaces.md::share-contract` | — |
| **FR-16** | 技能演进评估（轨迹 → 提案 → 门控） | upstream: vault-analyze-trace, vault-wikiskill-eval | `spec/04-interfaces.md::skill-evolution-contract` | — |
| **FR-17** | 生命周期 hook 管理（默认全关） | upstream: vault-hooks, hooks.json | `spec/04-interfaces.md::hooks-contract` | — |
| **FR-18** | OKF v0.2 → v0.3 迁移 | upstream: vault-lint --fix --migrate-v03 | `spec/04-interfaces.md::migration-contract` | — |
| **NFR-06** | 只读挂载兼容（EROFS） | upstream: install_plugin.py / vault_hooks.py 的 EROFS 处理 | `spec/04-interfaces.md::hooks-contract` | — |

## 未实现项的理由（沉默的缺席＝假绿）

- **FR-03**（已设计未实现）：编译需要判断（分类、命名、摘要），属于 agent 的活。本仓库只提供契约与体检， 不提供生成器——提供生成器就会把「不可复现的内容」伪装成确定性产物。
- **FR-04**（显式推迟）：依赖 agent 宿主的会话记录格式，不同宿主不同；且这一步是纯判断型。等出现第二个 宿主时再抽象，现在抽象必然抽错。
- **FR-09**（显式推迟）：写路径是风险与复杂度的主要来源，且「哪句是重述」需要语义判断。当前只提供 只读体检；修正由人或 agent 执行。等项目出现真实的批量修正需求（>20 处）再做。
- **FR-11**（显式推迟）：依赖 FR-14（patterns 仓）先存在。单独做联邦检索而没有可分享的库，是空转。
- **FR-13**（显式推迟）：上游用 9,505 行换一个好看的 3D 视图。导出单文件已满足「定位笔记」的用途； 常驻服务引入端口占用、进程生命周期、鉴权面，收益/成本比不划算。
- **FR-14**（显式推迟）：没有团队仓就没有分享。且这是唯一的外发路径，必须在 FR-15（DLP 门禁）之后才能做—— 顺序反了就是把泄漏做成流程。
- **FR-15**（显式推迟）：与 FR-14 同批。两者必须一起交付，否则「有分享没门禁」是不设防的外发通道。
- **FR-16**（显式推迟）：依赖轨迹采集（hook）与技能宿主。本仓库没有 agent 宿主，先做这一层就是给 自己不存在的场景写代码。
- **FR-17**（显式推迟）：没有 agent 宿主就没有 hook 宿主。默认全关这条原则已在 spec 中冻结，等宿主出现。
- **FR-18**（显式推迟）：当前没有 v0.2 存量库。迁移是纯写操作，等有真实存量再写——先写就会用想象的 旧格式去改真文件。
- **NFR-06**（显式推迟）：与 FR-17 同批（没有 hook 宿主）。写进本台账是为了让它被记着，而不是被遗忘。


