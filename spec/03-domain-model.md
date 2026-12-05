# 03 · 领域模型与不变量

## 1. 一个 bundle 只有四层

```
Layer 0  入口/审计      index.md  log.md  purpose.md
Layer 1  证据（不可变）  raw/<Title>.md  raw/assets/<Title>/
Layer 2  知识（可重写）  wiki/{sources,entities,concepts,patterns,synthesis}/*.md
Layer 3  索引（无 frontmatter）wiki/index.md  wiki/<subdir>/index.md
元数据   .ingest_cache.json   （sha256 → raw 相对路径）
```

**写权限是单向的**：`raw/` 只进不改，`wiki/` 可反复重写。这条约束是「事实变了但历史不能被改写」能安全成立的全部前提（对应 FR-01 的布局与 FR-02 的落盘位置）。

`bundle_root = "."`，`concepts_dir = "wiki"`，`okf_version` 写在根 `index.md` 的 frontmatter 里（`vault.rs::build_name_index` 读取）。FR-05 的 `bundle_okf_version` 字段就是从这里来的。

## 2. 实体

| 实体 | 定义 | 判据 |
| :--- | :--- | :--- |
| **Note** | 一个 `.md` 文件 = 一段文本 + 可能存在的 frontmatter + 正文 | `vault.rs::Note` |
| **Concept** | `wiki/**` 下**非保留名**的 Note | `wiki_notes()`；保留名 = `index.md`、`log.md` |
| **Reserved note** | `wiki/**/index.md`、`wiki/log.md` | 只受 §8/§9 的形状规则约束，不受 §4–§11 concept 规则约束 |
| **Raw source** | `raw/**` 下的 Note 或资产 | 不要求 frontmatter，不参与信任分层 |
| **Link** | 一条有向边，来自 `[[x]]`、`[x](y.md)`、或 frontmatter 的认识论字段 | `vault.rs::outbound_links` |
| **Broken link** | 源不在 `raw/` 且目标解析不到 | 计入 `broken_links` + `wanted_pages` |

**只有 `wiki/**` 的 Concept 才被体检。** 根文件（`purpose.md` 等）与 `raw/**` 完全不校验——它们不是"编译产物"，用编译产物的规则要求它们只会制造噪声。

## 3. 不变量

每条不变量都写成「什么条件下必须成立 + 破了会怎样 + 谁在测」。

| # | 不变量 | 破了会怎样 | 判据 |
| :--- | :--- | :--- | :--- |
| **I1** | 每个 Concept 的 frontmatter 必须有非空 `type` | 笔记无法被分类，索引表失去语义 | `conformance_errors` / `src/spec.rs::validation_messages` |
| **I2** | 正文脚注 `[^id]` 必须解析到 `sources[].id` 或 `[^id]:` 定义；**未使用引用机制的笔记不受此约束** | 假引用：看起来有出处，实际指不到任何证据 | `dangling_footnotes` / `src/spec.rs::footnotes_only_enforced_when_citations_used` |
| **I3** | 信任分层只看当前事件：`verified[].at >= generated.at` | 内容重新生成后旧验收仍然生效 → 已验证的可能是旧内容 | `trust_tier_counts` / `src/spec.rs::trust_tiers` |
| **I4** | `stale_after` 解析不出来 ⇒ 判为过期（fail-closed） | 「不知道是否过期」被误读成「没过期」 | `stale_notes` / `src/spec.rs::staleness_fails_closed` |
| **I5** | 围栏代码块与行内代码里的 `[[x]]` **不是**链接 | 文档里的示例把图污染成假的连通性 | `broken_links` / `tests/lint.rs::code_fences_and_spans_are_ignored` |
| **I6** | 表格里不得出现 `[[目标\|别名]]`（转义管道符） | Obsidian 与 OKF 消费者都解析不了该链接，笔记从图上消失 | `table_invariant_violations` |
| **I7** | 每个 Concept 至少有一条入链，且出现在根 `index.md` 里 | 写了但没人（和 agent）能找到 = 没写 | `orphan_notes` / `missing_from_index` |
| **I8** | `wiki/**/index.md` 与 `wiki/log.md` 不得有 frontmatter；`log.md` 的 `## YYYY-MM-DD` 逆序 | 保留文件被当成 Concept 校验，或审计顺序失效 | `conformance_errors` / `workspace_profile_warnings` |
| **I9** | 路径字段逃出 bundle 根 ⇒ `external`，不是「找到」 | `resource: ../../../../etc/passwd` 被当成本地证据 | `src/spec.rs::path_resolution_kinds` |

I9 与 I1–I8 的区别：前者是**安全边界**，后者是**知识质量**。两条线都在 FR-05 的报告里，但 `is_healthy` 只由硬错误决定（破链、表格、缺 frontmatter、schema），I7 属于 `strict_passed`。

## 4. 链接解析的优先级（必须确定，否则同名笔记会随机连错）

```
1. 精确 key（含路径，小写）
2. 目标小写形式
3. 目标 basename（小写）
4. 笔记 frontmatter 的 title
5. 笔记 frontmatter 的 aliases
```

别名索引的构建规则：**"路径段更少者胜"**（`set_alias`）。即 `BigQuery` 优先指向 `wiki/entities/BigQuery.md` 而不是 `wiki/sources/BigQuery.md`。同名冲突时不报错，只是确定性地选一个——这是一个已知的模糊点，写在 §6。

## 5. 状态机：一条笔记的生命周期

```
raw/<Title>.md          ← FR-02 写入即冻结（sha256 记录在正文头部）
   │ 编译（agent，FR-03 契约）
   ▼
wiki/<dir>/<Title>.md   generated.at = T0, 无 verified
   │ 出现在 index.md    ← 否则 I7 红
   │ 人工复核
   ▼
加上 verified[{by: human:<id>, at: T1 > T0}]   → trust = human-reviewed
   │ 内容重写（generated.at = T2 > T1）
   ▼
trust 回落为 unverified + stale_verification_notes   ← I3 在这里起作用
```

这张图是 I3 的可视化：**信任不是笔记的属性，而是「这次生成」的属性**。任何重写都会让旧验收失效，不需要谁记得去清。

## 6. 已知模糊点（登记，不假装没有）

1. **同名笔记**：两个不同目录下同名 `.md`，wikilink `[[X]]` 只能解析到一个（"路径段更少者胜"）。上游行为相同，对拍不会发现——这是**共享前提的错误**，不是被验证过的正确。
2. **`missing_from_index` 是子串匹配**：笔记名出现在 `index.md` 任意位置即算"已索引"，哪怕上下文无关。这是上游的宽松口径，我照搬以保持对拍（`tests/parity.rs`）。
3. **代码掩码不处理缩进式代码块**：只有围栏块与行内代码。缩进块里的 `[[x]]` 会误报破链。
4. **frontmatter 上限 16 KiB 是字节数**，不是字符数；含大量中文的 frontmatter 会先撞上上限。
