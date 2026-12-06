# 六组信号：症状与修法

| 信号 | 症状 | 修法 |
| :--- | :--- | :--- |
| `broken_links` | `[[X]]` 或 `[t](x.md)` 指不到任何笔记 | 补写笔记，或把链接改成已存在的目标；`wanted_pages` 按入链数排出"最该写的笔记" |
| `table_invariant_violations` | 表格里出现 `[[目标\|别名]]`（转义了管道符） | 去掉反斜杠：`[[目标|别名]]`。转义会让 Obsidian 与 OKF 消费者都解析不出这条链接 |
| `missing_frontmatter` | 概念笔记没有 YAML 头 | 补 `type`/`title`/`description`/`generated`；`verified` 只由人复核后写 |
| `conformance_errors` | `type` 为空、`sources` 形状不对、`stale_after` 解析不出、脚注无对应证据、Attested Computation 缺计算块 | 按消息逐条修；`stale_after` 解析不出会被判为**已过期**（fail-closed） |
| `dangling_footnotes` | 正文 `[^id]` 既不在 `sources[].id` 也不在正文定义里 | 补 `sources[].id`，或删掉这句引用 |
| `orphan_notes` / `missing_from_index` | 笔记零入链；笔记没出现在根 `index.md` | 加互链 + 在 `index.md` 对应表格加一行 |
| `stale_notes` / `stale_verification_notes` | 过了 `stale_after`；`verified` 全部早于 `generated.at` | 重新生成或重新验收；`verified` 早于生成时间**不算数** |

## 两条容易搞错的

1. **`verified` 不是"写过就永远有效"。** 判据是 `verified[].at >= generated.at`：内容一重新生成，旧验收自动作废。所以修完内容要重新走人工复核，而不是把旧 `verified` 留着。
2. **表格管道符那条只有 `--strict` 之外的硬错误里报。** 它是 `is_healthy` 的一部分，不是告警——因为它让笔记从图上消失。
