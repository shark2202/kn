# 设计：`kn` —— 一个独立的 OKF v0.3 库引擎

目标不是复刻 `knowledge-compiler`，而是**把它那套可判定的判据重新实现一遍，并证明判据一致**。所以这个仓库有两个硬要求：

1. 能真的用起来：`init → ingest → (compile) → lint → query → graph` 闭合。
2. 能被对拍：同一批 vault 上，我的验收结论必须和上游引擎逐字段一致，不一致的地方必须显式登记。

## 1. 目标与非目标

**做**（确定性部分，全部可单测）：

| 能力 | 命令 | 与上游的关系 |
| :--- | :--- | :--- |
| 脚手架 | `kn init <path>` | 布局一致（`raw/`、`wiki/<5 子目录>/`、根 `index.md`+`log.md`、无 frontmatter 的 `wiki/**/index.md`） |
| 抽取到 `raw/` | `kn ingest <file\|dir>` | 一致（SHA-256 缓存、`.ingest_cache.json`、写入 `raw/<Title>.md`），但只支持 md/txt/html |
| 验收 | `kn lint [--strict] [--json]` | **逐字段对拍**（见 `docs/parity.md`） |
| 检索 | `kn query "<q>"` | 同样的字段权重与 BM25 参数，排序实现独立 |
| 图 | `kn graph --out g.html` | 不同的渲染（2D canvas 单文件），相同的节点/边来源 |

**不做**（判断型或成本不划算，理由写在 `docs/research.md` §7）：
会话蒸馏、DIFF 修正、团队 patterns 分享、trace 聚类评估（都是 agent 按说明书做的活）、Office/PDF 抽取、`--fix` 就地改写、常驻 HTTP 服务、3D WebGL。

## 2. 模块与数据流

```
src/yaml.rs      frontmatter YAML 子集解析（禁 anchor/alias/tag，16 KiB 上限）
src/spec.rs      OKF v0.3 语义：信任分层、过期、路径解析、concept 校验、时间（无 chrono）
src/vault.rs     目录遍历、代码掩码、wikilink 别名索引、链接图
src/lint.rs      信号计算 -> Report（与上游 --json 同形）
src/query.rs     内存多字段 BM25
src/ingest.rs    抽取 + SHA-256 缓存 -> raw/
src/scaffold.rs  建库
src/graph.rs     单文件 HTML 导出（零外部请求）
src/json.rs      JSON 读写（无 serde_json：离线缓存里没有 ryu）
src/main.rs      参数、退出码、人读输出（含 `skill` / `mcp` 子命令）
src/mcp.rs       MCP 服务（stdio JSON-RPC 2.0）与 8 个工具
src/skill.rs     内嵌 skill registry（编译期 include_str!，只读）
src/hash.rs      SHA-256（ingest 缓存与 skill sha256 共用）
src/bin/         kn-mcp（MCP 服务入口）· trace（需求-设计链门禁）
```

数据流是单向的，没有全局状态：

```
文件 -> Note(text, doc, masked_body) -> Vault(notes, name_index) -> graph(inbound, broken) -> report
```

`lint` 是整个 engine 的核心：其余命令要么产出它读的输入（`init`/`ingest`），要么消费它的中间结构（`query` 读 `Vault`，`graph` 读 `Vault` + `run_lint`）。

## 3. 刻意与上游一致的地方（契约）

这些是**契约**，改动就会打破对拍：

1. **报告字段名与语义**：`broken_links` / `wanted_pages` / `table_invariant_violations` / `orphan_notes` / `missing_from_index` / `missing_frontmatter` / `conformance_errors` / `dangling_footnotes` / `stale_notes` / `stale_verification_notes` / `trust_tier_counts` / `epistemic_edge_counts` / `is_healthy` / `strict_passed`。
2. **两条健康线的定义**：`is_healthy` = 无破链 + 无表格管道符 + 无缺 frontmatter + 无 schema 错误；`strict_passed` 还要再加"无孤儿、无索引遗漏、无悬空脚注、无过期、无 log 警告"。
3. **信任分层判据**：`verified[].at >= generated.at` 才算数；`human:` 前缀需非空 id；`process:`/`team:`/`<tool>/<ver>` 算机器确认。
4. **`stale_after` fail-closed**：解析不了 → 过期。
5. **wikilink 解析优先级**：精确 key → 小写 key → basename → 标题/别名；别名索引"路径段更少者胜"。
6. **链接扫描只看代码之外**：围栏块与行内代码里的 `[[...]]` 不是链接。
7. **脚注只在笔记用了引用机制时才强制**（有 `sources[].id` 或有 `[^id]:` 定义）。
8. **退出码**：`0` 通过、`1` 有发现、`2` 用法/IO 错误。

## 4. 刻意不同的地方（实现选择）

| 上游 | 这里 | 为什么 |
| :--- | :--- | :--- |
| 自写 stdlib YAML 解析器（~2000 行），与 `yaml.safe_load` 行为对齐 | 自写 YAML **子集**解析器（`src/yaml.rs`，~400 行） | 见 D7：离线环境里没有可用的 YAML crate，而需要的子集很小 |
| PUA 字符掩码 + 修复后还原 | 等长空格掩码 | 只读引擎不需要还原偏移量，空格掩码足够且更难写错 |
| 单文件 ~3700 行的 lint | 拆成 `spec`（格式语义）+ `vault`（图）+ `lint`（信号）+ `yaml`（解析） | 判据与 I/O 分开后，语义函数可以单独测（`src/spec.rs` 内 12 条、`src/yaml.rs` 内 9 条） |
| `--fix` / `--migrate-v03` / `--portable-links` | 无写路径 | 写是风险的主要来源；修复交给人和 agent |
| 3D WebGL + HTTP 服务 + Mermaid 渲染 | 2D canvas 单文件导出 | 9,505 行换一个好看，不划算；`graph` 的用途是"定位笔记" |
| 10 个 `SKILL.md` | 无（只有 spec 里的编译契约） | 这里没有 agent 宿主；编译契约见 `spec/04-interfaces.md` §2 |

## 5. 关键决策记录

**D1 — 未实现的信号显式登记，而不是返回空列表。**
`run_lint` 报告里有 `not_implemented` 字段，列出上游有、我没有的信号（`stale_syntheses`、`unlinked_mentions`、`strict_drift*`、`legacy_sources_notes`、`--fix` 相关四项）。原因：如果我也输出一个恒为 `[]` 的 `stale_syntheses`，那么"没检查"就会伪装成"检查通过"。`tests/test_parity.py::test_not_implemented_is_declared_not_empty` 会断言"上游有而我没有的字段"与这份登记**恰好相等**——多一个（偷偷少检查）少一个（登记过期）都会红。

**D2 — 对拍要覆盖"红"，不能只覆盖"绿"。**
一个在健康库上给出 `is_healthy: true` 的引擎，可能只是因为它什么都没检查。所以 `tests/fixtures/broken-vault/` 逐条植入 8 类缺陷 + 1 篇健康对照，两边都必须报出**同样的文件、同样的类、同样的消息文本**。绿库只能证明"不误报"，红库才证明"能报"。

**D3 — 对拍曾经是两层的，现在是单层的（并且这是有代价的）。**
最初的做法是双保险：`tests/golden/*.json` 是上游 linter 的实跑快照（保证离线可跑），`KN_UPSTREAM=<clone>` 时再实跑上游引擎（保证快照没僵化）。
后来为了把仓库改成纯 MIT，两类**上游派生**文件被移除：快照本身、以及上游的样例库 fixture（它们是 Apache-2.0，本仓库无权改成 MIT）。
代价是明确的：**对拍从「任何人离线可复现」降级为「需要上游 clone」**。现在剩下的是
`declared_not_implemented_fields_are_never_emitted`（hereditary 的自我一致性检查，不需要上游）+ `live_parity_when_upstream_available`（需要上游，逐字段比对三方库）。
这条决策记录在这里而不是悄悄改掉测试，是因为「CI 绿」不再等于「与上游一致」——那是读者最容易搞错的一点。

**D4 — 根目录先 `resolve()`。**
`Vault.__init__` 第一行 `Path(root).expanduser().resolve()`。不这么做，在 macOS 上（`/var` → `/private/var`）用 `tempfile` 建库时，`relative_to` 校验会全部失败，`notes` 静默读成空字典——engine 报"0 篇笔记、健康"，一切看起来正常。这是我在开发中真实踩到并靠 `tempfile` 测试抓到的第一个 bug，也是上游测试套件在 macOS 上的两个红（`docs/research.md` §6.4）。

**D5 — 显式目标 vs 批量扫描，失败策略不同。**
`kn ingest deck.pptx` 直接 `ValueError` + 退出码 2；`kn ingest some_dir/` 里遇到不支持的类型只记 `skipped` 并继续。理由：显式点名一个文件却没做事却返回成功，是假绿；批量扫描里为一个 pdf 崩掉整个目录，是不必要的脆弱。

**D7 — Rust，且不引 YAML crate。**
实现语言是 Rust。第一版是 Python（`knc/` 8 个模块 1,941 行 + 4 个测试文件 56 个用例，通过 `pyproject.toml` 暴露 `kn` 命令，依赖 PyYAML）；Rust 版与上游对拍通过、64 个测试全绿之后，该实现连同其打包与测试归档一并删除（`kn/` 不在 git 版本控制下，此删除不可逆；保留下来的是它的决策与坑，而不是代码）。移植时遇到的第一个约束是环境：`crates.io` 不可达，本地 registry 缓存里有 `sha2`/`regex`/`clap`，**没有**任何 YAML crate。于是 frontmatter 解析器自己写（`src/yaml.rs`）——只覆盖 OKF 需要的子集：嵌套映射、块序列、折叠/字面标量、引号与流式 `[]`/`{}`、注释。

这个约束反而合算：**禁 anchor/alias/tag 从"正则扫描"变成了"解析器根本不认识它们"**，而且 400 行可逐行审。代价是三个坑，都是移植时真实踩到的：
1. `regex` crate **不支持 look-around**。上游的 `(?<!!)\[...\]\(...)`（排除图片）、`(?!:)`（脚注引用 vs 定义）、`(?=$|...)`（日志日期边界）全都得改写：改为捕获可选前缀再用代码判断。
2. YAML 注释必须先剥掉再扫"禁止构造"，否则 `# when status != implemented` 会被当成 tag（`!`）。这是我自己测试先红才发现的。
3. 报告里的 `Int` 与 `UInt` 在结构比较时不等价，对拍要按数值比较（`tests/parity.rs::json_eq`）。

**D6 — BM25 权重照抄，排序实现重写。**
`k1=1.5, b=0.75`，title 3.0 / aliases 2.5 / tags 2.0 / headings 1.5 / body 1.0。这套权重是上游调过的经验值，没有理由重新发明；但打分代码是自己写的（`tests/test_engine.py` 断言相关查询排第一、无关查询返回空）。

## 6. 编译步骤（raw → wiki）怎么用

本引擎**故意不实现**这一步（它是判断型的）。正确用法是让 agent 按固定契约写：

1. `kn ingest <source>` 把证据落到 `raw/`（有 SHA-256，可判断"这份材料进过库"）。
2. agent 读 `raw/<Title>.md` 与 `index.md`、`purpose.md`，按 `type` 分类，写 `wiki/<dir>/<Title>.md`。
3. 每篇必须：`type` 非空、`sources[].id` 与脚注对应、`generated.by/at` 填写、**不要写 `verified`**（那是人工验收才写的）。
4. 在 `index.md` 对应表格里加一行（否则 `missing_from_index` + `orphan_notes` 会红）。
5. `kn lint --strict` 必须退出 0；`kn query "<主题>"` 应该能命中新笔记。
6. 人工复核后，把 `verified: [{by: human:<id>, at: <晚于 generated.at 的时间>}]` 加进去，信任层才会变成 `human-reviewed`。

第 6 步的时间戳顺序是这套设计的全部意义所在：**验证必须晚于内容生成**，否则不算数。

## 7. 已知边界

- 代码掩码不处理**缩进式代码块**（只有围栏块与行内代码）。上游处理了。缩进块里出现 `[[x]]` 会误报破链——概率低，未实现，已在此登记。
- `missing_from_index` 是子串匹配（与上游同）：把笔记名写进 `index.md` 的任何位置都算"已索引"，哪怕上下文无关。
- 不检查 UTF-8 解码失败、不检查未闭合围栏（上游会报警告并跳过 `--fix`）；我这里读文件用 `errors="replace"`，坏字节会以替换字符出现在正文里，不产生信号。
- `graph --out` 把笔记正文前 4000 字符内嵌进 HTML，超出部分标注 `[truncated]`。
- 无并发保护：多个 `kn` 进程同时写同一个 vault 的 `.ingest_cache.json` 会互相覆盖（单机单用户定位下可接受）。
- **MCP 只实现工具面**：没有 `resources` / `prompts` / `sampling`，也没有 SSE 或 HTTP 传输。主机若要求这几项，需要再扩。
- **没有外部 skill 入口**：`docs/agent-surface.md` §5.3 提到的 `--allow-external` + sha256 白名单未实现；
  目前只有编译期嵌入的 5 个 skill，因此不存在"从磁盘加载任意 skill"的攻击面。
- **CJK 分词是自己加的，不是上游行为**：上游用 `\w+`，中文整句会成为一个 token，`分-区` 命不中
  `按天分区`。本引擎对无空格文字（CJK/假名/谚文）同时索引**单字与二元组**，查询侧用同一函数，
  所以 `分区` 与单字 `分` 都能命中。代价是无空格文本的 token 数约 2 倍（内存里现算，不落盘）。
  这条是**刻意偏离上游**的地方之一：偏离的理由是可判定性（能搜到 vs 搜不到），不是口味。
