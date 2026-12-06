# 04 · 接口契约

对外只有两类接口：**CLI（含 JSON 报告）** 与 **给 agent 的文档契约**。没有常驻服务、没有 SDK、没有网络协议——这是 `NFR-01` 的直接后果。

## 1. CLI 表面（已实现）

```bash
kn init   <path> [--title T] [--json]
kn ingest <target> [--vault V] [--force] [--json]
kn lint   [--vault V] [--strict] [--json]
kn query  <text>   [--vault V] [--limit N] [--json]
kn graph  [--vault V] [--out FILE.html]
kn --version | --help
```

| 契约 | 内容 | 判据 |
| :--- | :--- | :--- |
| 退出码 | `0` 通过 / `1` 有发现 / `2` 用法或 IO 错误 | `tests/engine.rs::cli_lint_exit_codes`、`::cli_missing_vault_is_exit_2` |
| `--json` | 每条命令一个 JSON 文档，字段名稳定 | `tests/engine.rs::cli_json_report_is_parseable` |
| 缺省 vault | 从 CWD 向上找 `index.md` + `wiki/`；找不到退出 2 | `::cli_missing_vault_is_exit_2` |
| 幂等 | `init`/`ingest` 重跑不重复写 | `tests/engine.rs::scaffold_is_idempotent` |

`lint --json` 的字段就是 `docs/parity.md` 里对拍的那张表；未实现的信号在 `not_implemented` 里显式列出（`src/lint.rs::NOT_IMPLEMENTED`），而不是返回空列表。

## 2. 编译契约（FR-03，agent 执行，不由本引擎实现）

本引擎**只提供判据**，不提供生成器。agent 写 `wiki/` 时必须满足：

| # | 要求 | 违反后的信号 |
| :--- | :--- | :--- |
| C1 | frontmatter 有非空 `type` | `conformance_errors` |
| C2 | `sources[].id` 与正文 `[^id]` 一一对应（或正文定义 `[^id]:`） | `dangling_footnotes` + `conformance_errors` |
| C3 | `generated.by` + `generated.at`（带 UTC 偏移） | 警告；缺失时 `vault.rs::generated_at` 返回 `None`，信任门控失效 |
| C4 | **不写 `verified`** ——那是人工复核才写的 | 写了就自我授予信任（见 `docs/research.md` §6.1） |
| C5 | 出现在根 `index.md` | `missing_from_index` |
| C6 | 与同主题笔记互链（至少一条入链） | `orphan_notes` |

`kn lint --strict` 退出 0 是 C1–C6 的合成判据。

## 3. 蒸馏契约（FR-04，推迟）

会话 → 笔记的接口与 FR-03 完全相同：输出必须是满足 C1–C6 的 `wiki/**` 笔记。推迟的理由是**宿主的会话记录格式不统一**（`why_not` 见台账），不是接口没想好。

## 4. 检索契约（FR-10；FR-11 推迟）

| 契约 | 内容 |
| :--- | :--- |
| 排序 | 多字段 Okapi BM25：`k1=1.5 b=0.75`，title 3.0 / aliases 2.5 / tags 2.0 / headings 1.5 / body 1.0 |
| 索引 | **不落任何索引文件**（`src/query.rs::search` 每次现算） |
| 空结果 | 空数组 + 退出码 1（不是错误） |
| 输出 | `path` / `title` / `score`（4 位小数）/ `excerpt`（≤ 240 字符） |

FR-11 的联邦检索若实现，必须标注每条命中的来源库；它的前置是 FR-14。

**与上游的一处已知差异**：上游默认不检索 `raw/`（`--include-raw` 是 opt-in，权重 0.7）；
本引擎把 `raw/` 也纳入索引且不加权。这是有意的简化——证据可搜到比"搜不到"更有用，
但它**不是**对拍结论的一部分（`query` 排序未与上游做等价性比较，见 `docs/parity.md` §5）。

## 5. 图导出契约（FR-12 已实现；FR-13 推迟）

`kn graph --out FILE.html` 输出**单个自包含文件**：

- 节点 = 每篇笔记（`id`/`title`/`type`/`body`/`inbound`），正文超过 4000 字符标记 `truncated`
- 边 = 去重后的入链节点对
- **零外部请求**：文件内不含 `http://` / `https://` 引用（`tests/engine.rs::graph_export_is_self_contained`）

FR-13 常驻服务若实现，唯一附加约束是**只监听 127.0.0.1**（loopback-only）。

## 6. 修正契约（FR-09，推迟）

若实现，必须是 plan-and-apply：

```
kn correct --dry-run   # 默认；打印将要改什么，绝不写盘
kn correct --apply     # 显式写
```

三条硬约束（写进台账的验收判据）：
1. `raw/` 下零改动（可用前后 sha256 比对证明）
2. 改动只发生在 `wiki/` 的"当前认知"笔记
3. 把散落重述替换为链接，而不是复制一份新的事实陈述

## 7. 分享与 DLP 契约（FR-14 / FR-15，同批推迟）

顺序是**契约的一部分**：

```
本地 vault ──(脱敏)──> 团队 patterns 仓 ──(ff-only)──> 本地 vault
                ▲
        FR-15 DLP 门禁必须先于 FR-14 存在
```

| 项 | 约束 |
| :--- | :--- |
| 脱敏范围 | 私有实体名、本地绝对路径、断链 → 必须为零 |
| 失败方式 | **fail-closed**：发现即非 0 退出，不提供"警告后继续" |
| 拉取 | `--ff-only`；落后时拒绝，不自动合并 |
| 本地影响 | 分享前后 `raw/` 零改动 |

## 8. 技能演进契约（FR-16，推迟）

```
轨迹（脱敏）→ 聚类 → SKILL.md 候选 → holdout 评估 → 采纳 / 回滚
```

| 项 | 约束 |
| :--- | :--- |
| 轨迹脱敏 | 密钥、本地路径、用户名必须被抹掉后才落盘 |
| 判据 | **非对称**：候选技能在旧用例上退步即回滚（不是"新用例分数更高就采纳"） |
| 落点 | 只写 `wiki/skill-impact.md` 一本账 |

## 9. Hook 与只读挂载（FR-17 / NFR-06，同批推迟）

| 项 | 约束 |
| :--- | :--- |
| 默认值 | 所有 hook **默认关闭**（上游 `hooks.json` 三个 `"enabled": false` 是正确默认） |
| 启用 | 必须显式 `enable`，且记录启用了哪一个 |
| 只读挂载 | 插件目录不可写（EROFS）时，用户级配置写入独立命名空间（`kc-user-*`），**不写插件目录** |

## 10. 迁移契约（FR-18，推迟）

```
kn migrate --to 0.3 --dry-run   # 默认
kn migrate --to 0.3 --apply
```

| 项 | 约束 |
| :--- | :--- |
| 幂等 | 二次执行零改动 |
| 目标 | 迁移后 `conformance_errors` 为空 |
| 范围 | `index.md`/`log.md`/子目录 `index.md`/裸 bundle-root 路径字段 |

## 11. 离线契约（NFR-01）

| 项 | 约束 | 判据 |
| :--- | :--- | :--- |
| 网络 | 除显式 URL 输入外不发起任何连接 | 全部命令在无网络下可用 |
| 产物 | 导出物不含 `http(s)://` | `tests/engine.rs::graph_export_is_self_contained` |
| 依赖 | 仅 `sha2` + `regex`；无 YAML crate（离线环境里没有） | `Cargo.toml` |

## 12. 契约变更的代价

这四类契约（CLI 表面、JSON 字段、编译契约 C1–C6、分享顺序）一旦发布，改动就要同步三处：`src/`、`spec/requirements.yaml`、`tests/`。`cargo test --test traceability` 会在漏改时变红——这是"契约"与"愿望"的区别。

## 13. MCP 与 skill 契约（FR-19 / FR-20）

### 13.1 传输与生命周期

```
host ──spawn──> kn-mcp（stdin/stdout，换行分隔 JSON-RPC 2.0）──spawn──> 无
```

- **不开端口**：没有 socket、没有 HTTP、没有常驻进程。`NFR-01` 的离线约束因此继续成立。
- 主机关闭 stdin 即退出；不写 pid 文件、不装服务。
- `kn mcp` 是**代理**：按 `KN_MCP_BIN` → 与 `kn` 同目录 → `PATH` 查找 `kn-mcp`。
  找不到就退出 `2` + `KN-MCP-001`——**不静默降级成空工具表**，否则主机分不清
  "装坏了"和"这个引擎本来就没工具"。

### 13.2 方法

| 方法 | 结果 |
| :--- | :--- |
| `initialize` | `protocolVersion`（`2024-11-05`）+ `capabilities.tools` + `serverInfo` |
| `tools/list` | 8 个工具，每个都带 `inputSchema` |
| `tools/call` | `content[{type:"text",text:<JSON>}]` + `isError` |
| `ping` | `{}` |
| 未知方法 | JSON-RPC 错误 `-32601` |
| 通知（无 `id`） | **不回复**（协议要求，测试钉住） |

### 13.3 同源（可机检的那一条）

| 操作 | 要求 | 判据 |
| :--- | :--- | :--- |
| `kn_lint` vs `kn lint --json` | 逐字节相同 | `tests/mcp.rs::lint_and_query_match_cli` |
| `kn_query` vs `kn query --json` | 逐字节相同 | 同上 |
| `skill_list` / `skill_get` vs CLI | 逐字节相同 | `tests/mcp.rs::skill_list_matches_cli`、`::skill_get_matches_cli` |

实现上不是"两边各写一遍再对拍"，而是两边调用同一个函数；测试只是防止将来有人把它拆开。

### 13.4 写入限制

写工具（`kn_graph` / `kn_ingest` / `kn_init`）在 `--root` 下受限：越界以 **tool error**
（`isError: true`）+ `KN-SEC-001` 拒绝，而不是 RPC 错误——诊断要给 agent 看见。
`kn_ingest` 默认不 `--force`：重复摄入只报去重。

### 13.5 skill 只读分发

| 命令 | 返回 | 写盘 |
| :--- | :--- | :--- |
| `skill list [--tool T] [--tag X]` | name/description/version/tool/triggers/tags/references/sha256 | 否 |
| `skill get <name>[@ver]` | SKILL.md 正文 + 文件索引（path/bytes/sha256） | 否 |
| `skill read <name> <path>` | 单个参考文件正文 + sha256 | 否 |

- 内容**编译期嵌入**（`include_str!`）：没有 manifest 文件可漂移，`sha256` 由内容算出。
- 诊断码：`KN-SKILL-001` 未知 skill、`002` 未知文件、`003` requires 不满足；均退出 `2`。
- 输出确定：无时间戳、无绝对路径（`tests/skill.rs::get_is_deterministic`）。
- 不执行内容：`SKILL.md` 里的脚本块原样返回（`::skill_commands_write_nothing_and_do_not_execute_content`）。
