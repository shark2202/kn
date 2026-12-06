# 对拍：`kn lint` vs 上游 `vault-lint`

对拍的是**结论**，不是代码：同一批输入文件，两个独立实现必须给出逐字段相同的报告。

> **状态变更（重要）**：本仓库原先把上游报告的 `--json` 快照提交在 `tests/golden/`，使对拍**离线可跑**。
> 那些快照是上游工具的输出、绿库 fixture 是上游样例库的拷贝，属于 Apache-2.0（Google LLC）；
> 本仓库已改为纯 MIT，无法把这两类文件转成 MIT，因此**已全部移除**（见 commit「license: MIT …」之后的
> `license: remove upstream-derived fixtures …`）。
>
> 结果是：**对拍从「任何人离线可复现」降级为「需要一个上游 clone 才能复现」**。下面 §1–§2 的表格是
> 2026-12 在 commit `8d6e9e0` 上的实测记录，不再是可离线复跑的断言；现在能机检的只有 §3 的两条。

## 1. 历史实测记录：健康库（上游 `examples/starter-vault`，32 个 md）

| 字段 | 上游 | `kn` |
| :--- | :--- | :--- |
| `total_markdown_files` / `total_wiki_notes` | 32 / 21 | 32 / 21 |
| `broken_links` / `wanted_pages` | 0 / 0 | 0 / 0 |
| `table_invariant_violations` | 0 | 0 |
| `orphan_notes` / `missing_from_index` / `missing_frontmatter` | 0 / 0 / 0 | 0 / 0 / 0 |
| `conformance_errors` / `dangling_footnotes` | 0 / 0 | 0 / 0 |
| `trust_tier_counts` | `{unverified:20, machine-confirmed:1, human-reviewed:0}` | 同 |
| `epistemic_edge_counts` | `{CORROBORATES:8, COMPLEMENTS:39, EXTENDS:8, CONTRADICTS:1, SUPERSEDES:1}` | 同 |
| `is_healthy` / `strict_passed` | `true` / `true` | `true` / `true` |

## 2. 历史实测记录：缺陷库（`tests/fixtures/broken-vault`，本仓库自有，11 个 md）

| 植入的缺陷 | 期望信号 | 上游 | `kn` |
| :--- | :--- | :--- | :--- |
| `[[Nonexistent Note]]` | `broken_links` + `wanted_pages` | 1 | 1 |
| 表格里 `[[Note\|alias]]` | `table_invariant_violations` | 1 | 1 |
| 概念笔记没有 YAML 头 | `missing_frontmatter` + `conformance_errors` | 1 + 1（`Missing YAML frontmatter block`） | 同 |
| `stale_after: "next tuesday"` | `conformance_errors` + `stale_notes` | `Invalid RFC 3339 date/datetime in 'stale_after': 'next tuesday'` | 同（含引号格式） |
| `verified.at` 早于 `generated.at` | `stale_verification_notes` + 信任降为 `unverified` | 1 | 1 |
| 脚注 `[^ghost]` 无对应证据 | `dangling_footnotes` + `conformance_errors` | 1 + 1 | 同 |
| 笔记 0 入链 / 未进索引 | `orphan_notes` / `missing_from_index` | 4 / 6 | 4 / 6 |

`broken-vault` 仍在仓库里（MIT，本仓库编写），所以 §2 的**输入**没变；变的是**基准**——原来的
金标准是上游快照，现在得现场跑上游才拿到。

## 3. 现在还能机检的两条（NFR-08 的当前形态）

```bash
cd kn
cargo test --test parity                       # 只有 1 条：声明的 not_implemented 不许自我矛盾
KN_UPSTREAM=/path/to/knowledge-compiler \
  cargo test --test parity -- --nocapture      # 额外 1 条：现场跑上游，逐字段比对
```

| 检查 | 需要上游吗 | 证明什么 |
| :--- | :--- | :--- |
| `declared_not_implemented_fields_are_never_emitted` | 否 | `not_implemented` 非空，且这些字段确实没被自己的报告输出（声明没说谎的另一半） |
| `live_parity_when_upstream_available` | **是** | 对 3 个库（`kn init` 现造的、`green-vault`、`broken-vault`）逐字段一致；且「上游有我没有」的字段集合**恰好等于** `not_implemented` |

## 4. 不参与对拍的信号（显式登记）

```
legacy_sources_notes   stale_syntheses   unlinked_mentions
strict_drift           strict_drift_passed
fixed_files            migrated_sources_files   migrated_v03_files   portable_links_files
```

前半是启发式检查，后半是 `--fix` 写操作的产物（本引擎无写路径）。live 对拍会断言：
**上游报告里有、我这里没有的字段，必须恰好等于这份登记**；多一个（偷偷少检查）少一个（登记过期）都会红。

## 5. 这份对拍**不**覆盖什么

1. **只覆盖 lint。** `query` 的排序、`graph` 的渲染、`ingest` 的抽取产物都没做等价性比较。
2. **没有上游 clone 就没有对拍证据。** 这是移除快照后的直接代价，别把「CI 绿」读成「与上游一致」——
   CI 跑的是 §3 的第一条，它不碰上游。
3. **消息文本只在 §2 覆盖到的缺陷类上验证过。** 未覆盖的措辞可能漂移，而 `is_healthy` 仍会正确变红。
4. **fixture 都是小库**（11 篇 / 8 篇）。规模效应没有覆盖。
5. **没有验证上游的判定本身是对的**——只验证「两个独立实现得出同一结论」。若两边共享同一个错误前提
   （例如 OKF §5.3 被两边同样理解错），对拍不会发现。
