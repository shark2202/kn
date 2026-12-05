# 01 · 产品定义与对等声明

## 1. 一句话

**`kn` 是一个本地优先的 OKF v0.3 知识库引擎**：把原始证据（文件/会话）编译成一套可体检的 Markdown 知识包，并保证「知识库腐坏」这件事在任何时刻都能被一条命令发现。

## 2. 对等基线（「对等」的可判定含义）

对等不是「功能看起来差不多」，而是**可逐项映射**。基线固定为：

| 项 | 值 |
| :--- | :--- |
| 上游仓库 | `GoogleCloudPlatform/knowledge-compiler` |
| 版本 / commit | v1.3.2 / `8d6e9e0` |
| 规范 | OKF v0.3（pre-1.0，含 v0.2 兼容） |
| 上游接口面 | 10 个 agent skill / 12 个 console script / 3 个 hook / 1 个 sidecar |

映射规则：上游每一个**能力**必须落到本产品的一条 `FR`/`NFR`，且状态只能是三选一：

| 状态 | 含义 | 判据 |
| :--- | :--- | :--- |
| `implemented` | 本仓库有实现且被测试钉住 | 需求台账里至少 1 个真实测试引用 |
| `designed` | 契约已冻结，实现留给 agent（判断型） | 有可判定的契约文本 + `why_not` |
| `deferred` | 明确不做，并写明在什么条件下才做 | 有 `why_not` |

**没有第四种状态。** 一条需求既不在实现里、也不在「已设计」或「显式推迟」里，等于被悄悄丢掉——`tools/trace.py` 会红。

## 3. 对等映射表（上游能力 → 本产品需求）

| 上游能力 | 需求 | 状态 |
| :--- | :--- | :--- |
| `vault-init` | FR-01 | implemented |
| `vault-extract` | FR-02 | implemented（md/txt/html 子集） |
| `/ingest` pass1+pass2 | FR-03 | designed |
| `/distill-session` | FR-04 | deferred |
| `vault-lint` | FR-05 | implemented |
| OKF §5.3 信任分层 | FR-06 | implemented |
| OKF §5.5 过期 | FR-07 | implemented |
| OKF §4.1 认识论边 | FR-08 | implemented |
| `vault-correct` | FR-09 | deferred |
| `vault-query` | FR-10 | implemented |
| `vault-query --federated` | FR-11 | deferred |
| `vault-graph --export` | FR-12 | implemented（2D 单文件） |
| `vault-graph --serve` + sidecar | FR-13 | deferred |
| `vault-sync-patterns share/pull` | FR-14 | deferred |
| `vault-sanitize-check` | FR-15 | deferred |
| `vault-analyze-trace` + `vault-wikiskill-eval` | FR-16 | deferred |
| `vault-hooks` | FR-17 | deferred |
| `--fix --migrate-v03` | FR-18 | deferred |
| 离线门禁 | NFR-01 | implemented |
| 确定性 CLI | NFR-02 | implemented |
| `STABILITY.md` 退出码 | NFR-03 | implemented |
| 16 KiB + 禁 anchor | NFR-04 | implemented |
| （本产品新增，源自实测） | NFR-05 | implemented |
| EROFS 挂载兼容 | NFR-06 | deferred |
| `log.md` §9 | NFR-07 | implemented |
| （本产品新增，跨实现） | NFR-08 | implemented |

统计：共 26 条需求，三种状态各几条**见 [`05-traceability.md`](05-traceability.md) 首行**——那是 `trace --write` 生成的，本文件不手填数字（手填的数字会漂移且不会变红）。

## 4. 用户与场景

| 用户 | 场景 | 用到的需求 |
| :--- | :--- | :--- |
| 单个开发者 + AI agent | 让 agent 跨会话记住架构决策 | FR-01/02/03/05/10 |
| 技术负责人 | 给团队的共享知识库做 CI 门禁 | FR-05/06/07 + NFR-03 |
| 安全/合规 | 把知识外发前做脱敏检查 | FR-14/15 |
| 工具链作者 | 想验证「我实现的 OKF 对不对」 | NFR-08 |

## 5. 非目标（明确不做，且不做是有理由的）

| 非目标 | 理由 |
| :--- | :--- |
| 多用户 / 权限 / 托管 | 定位单机。**代价**：信任层是自证的（见 `docs/research.md` §6.1），共享场景不能当安全边界 |
| 知识表示形式化（OWL/SHACL/推理） | OKF v0.3 本身就不是 KR 语言，没有形式语义可依 |
| 内容正确性保证 | 编译是判断型的，不可复现（FR-03 的 `why_not`） |
| 向量检索 / embedding | 千级体量下 BM25 + 图遍历够；索引是纯复杂度 |
| GUI 编辑器 | Obsidian 已经是 |
| 实时协作 / CRDT | 用 git + `--ff-only` 代替，冲突交人 |

## 6. 与其它文档的关系

```
spec/01-product.md       ← 你在这里：产品是什么、对等谁
spec/02-requirements.md  ← 需求为什么是这些（五种腐坏 → 需求组）
spec/03-domain-model.md  ← 领域模型与不变量（I1–I9）
spec/04-interfaces.md    ← 对外契约（CLI/JSON/退出码/编译契约）
spec/05-traceability.md  ← 生成的双向矩阵（需求 ↔ 设计 ↔ 测试）
docs/research.md         ← 为什么这么设计（上游调研）
docs/design.md           ← 引擎怎么实现
docs/parity.md           ← 与上游对拍的实测结果
```
