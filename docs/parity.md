# 对拍：`kn lint` vs 上游 `vault-lint`

对拍的是**结论**，不是代码。同一批输入文件，两个独立实现必须给出**逐字段相同**的报告（`vault-lint --json` 的字段名与语义在 `docs/design.md` §3 里被当作契约）。

- 上游实现：`GoogleCloudPlatform/knowledge-compiler` commit `8d6e9e0`（v1.3.2），`scripts/vault_lint.py`
- 快照：`tests/golden/upstream-lint.json`（绿库）、`tests/golden/upstream-lint-broken.json`（红库）
- 断言：`tests/test_parity.py`

## 1. 绿库：`tests/fixtures/starter-vault`（上游官方样例，32 个 md）

| 字段 | 上游 | `kn` |
| :--- | :--- | :--- |
| `total_markdown_files` / `total_wiki_notes` | 32 / 21 | 32 / 21 |
| `bundle_okf_version` / `bundle_root` / `concepts_dir` | `0.3` / `.` / `wiki` | 同 |
| `broken_links` / `wanted_pages` | 0 / 0 | 0 / 0 |
| `table_invariant_violations` | 0 | 0 |
| `orphan_notes` / `missing_from_index` / `missing_frontmatter` | 0 / 0 / 0 | 0 / 0 / 0 |
| `conformance_errors` / `dangling_footnotes` | 0 / 0 | 0 / 0 |
| `stale_notes` / `stale_verification_notes` | 0 / 0 | 0 / 0 |
| `workspace_profile_warnings` | 0 | 0 |
| `trust_tier_counts` | `{unverified:20, machine-confirmed:1, human-reviewed:0}` | 同 |
| `epistemic_edge_counts` | `{CORROBORATES:8, COMPLEMENTS:39, EXTENDS:8, CONTRADICTS:1, SUPERSEDES:1}` | 同 |
| `is_healthy` / `strict_passed` | `true` / `true` | `true` / `true` |

## 2. 红库：`tests/fixtures/broken-vault`（植入 8 类缺陷 + 1 篇健康对照）

绿库只证明"不误报"。这一组是真正的证据：**每个信号都必须真的变红**。

| 植入的缺陷 | 期望信号 | 上游 | `kn` |
| :--- | :--- | :--- | :--- |
| `[[Nonexistent Note]]` 指向不存在的笔记 | `broken_links` + `wanted_pages` | 1（`Nonexistent Note`） | 1（同） |
| 表格里 `[[Note\|alias]]` 转义了管道符 | `table_invariant_violations` | 1 | 1 |
| 概念笔记没有 YAML 头 | `missing_frontmatter` + `conformance_errors` | 1 + 1（`Missing YAML frontmatter block`） | 同 |
| `stale_after: "next tuesday"` 解析不出 | `conformance_errors` + `stale_notes`（fail-closed） | `Invalid RFC 3339 date/datetime in 'stale_after': 'next tuesday'` | 同（含引号格式） |
| `verified.at` 早于 `generated.at` | `stale_verification_notes` + 该笔记信任降为 `unverified` | 1 | 1 |
| 脚注 `[^ghost]` 既不在 `sources[].id` 也无定义 | `dangling_footnotes` + `conformance_errors` | 1 + 1 | 同 |
| 笔记 0 入链 | `orphan_notes` | 4 | 4 |
| 笔记未出现在 `index.md` | `missing_from_index` | 6 | 6 |
| （健康对照）`Present.md` 引用可解析、验证是当前的 | 不产生任何信号，信任 `human-reviewed` | — | 同 |

汇总一致：`trust_tier_counts = {unverified:6, machine-confirmed:0, human-reviewed:1}`、`epistemic_edge_counts = {COMPLEMENTS:1, 其余 0}`、`is_healthy = false`、`strict_passed = false`。

## 3. 不参与对拍的信号（显式登记）

上游报告里这些字段我没有实现，因此不输出、也不假装是空的：

```
legacy_sources_notes   stale_syntheses   unlinked_mentions
strict_drift           strict_drift_passed
fixed_files            migrated_sources_files   migrated_v03_files   portable_links_files
```

前六个是"漂移/未链接提及/旧式 sources"这类启发式检查；后四个是 `--fix` 系列写操作的产物，本引擎无写路径（理由见 `docs/design.md` §7）。

`tests/test_parity.py::test_not_implemented_is_declared_not_empty` 断言：**"上游报告里有、我这里没有"的字段集合，必须恰好等于这份登记**。偷偷少检查会红（多出未登记字段），登记过期也会红（登记了但已实现）。

## 4. 怎么复跑

```bash
# 1) 离线：与冻结快照对拍（任何机器都能跑）
cd kn && cargo test --test parity

# 2) 在线：实跑上游引擎对拍（需要一份 clone）
KN_UPSTREAM=/path/to/knowledge-compiler cargo test --test parity -- --nocapture

# 3) 人眼看一遍
cargo run --quiet -- lint --vault tests/fixtures/broken-vault --strict; echo "exit=$?"
```

本次开发环境下三者结果：离线 `4 passed`、在线 `4 passed`（含 live 用例）、红库 `exit=1`。

## 5. 这份对拍**不**覆盖什么

诚实标注边界，防止把"对上了"读成"整体正确"：

1. **只覆盖 lint。** `kn query` 的排序、`kn graph` 的渲染、`kn ingest` 的抽取产物都没有与上游做等价性比较（BM25 权重照抄，但打分实现独立，排序结果不保证逐位相同）。
2. **消息文本只对 fixture 覆盖到的缺陷类验证过。** 例如"有 frontmatter 但 `type` 为空"这类，我的措辞与上游一致但未被 fixture 钉住；未覆盖的措辞可能漂移，而 `is_healthy` 仍会正确变红。
3. **快照有保质期。** 上游 `vault_lint.py` 改了字段或语义后，冻结的 golden 会记录旧行为；这时只有 live 对拍（`KN_UPSTREAM`）能发现。golden 与 live 两层并存就是为了这个。
4. **两个 fixture 都是小库。** 32 篇 / 11 篇。规模效应（几千篇时的别名索引歧义、同名笔记、深层相对路径）没有覆盖。
5. **没有验证上游对 fixture 的判定本身是对的**——只验证"两个独立实现得出同一结论"。若两边共享同一个错误前提（例如 OKF §5.3 被两边同样理解错），对拍不会发现。
