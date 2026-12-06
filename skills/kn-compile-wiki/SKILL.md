---
name: kn-compile-wiki
description: 把 raw/ 里的证据编译成 wiki/ 笔记：六条硬要求、不写 verified、索引与互链。
version: 1.0.0
tool: kn
applies_to: 刚 ingest 完、需要把原始证据变成可检索可体检的知识
triggers:
  - 编译
  - 写成笔记
  - 整理成 wiki
  - compile
  - 生成知识条目
tags:
  - 编译
  - wiki
  - frontmatter
requires: ">=0.2.0"
references:
  - references/frontmatter.md
---

# 编译（raw/ → wiki/）

这一步是**判断型**的：分类、命名、摘要、哪两篇该互链，都由你决定。引擎只提供判据。

## 六条硬要求（C1–C6，缺一条 `kn lint --strict` 就不放过）

| # | 要求 |
| :--- | :--- |
| C1 | frontmatter 有非空 `type` |
| C2 | 正文 `[^id]` 与 `sources[].id` 一一对应（或正文用 `[^id]:` 定义） |
| C3 | 写 `generated.by` + `generated.at`（带 UTC 偏移，如 `2026-01-01T00:00:00Z`） |
| C4 | **不要写 `verified`** —— 那是人工复核才写的 |
| C5 | 在根 `index.md` 的对应表格加一行 |
| C6 | 至少一条入链（与同主题笔记互链） |

字段模板见 `references/frontmatter.md`。

## 为什么 C4 不能破

信任分层判据是 `verified[].at >= generated.at`。你自己写 `verified: {by: human:me}`，等于**自我授予**"已人工验收"。
这条不是格式洁癖：它是这套设计里唯一挡住"内容改过但没人再看"的机制。写了就等于把它关掉。

## 怎么做

1. 读 `raw/<标题>.md`，先看开头记录的 `source` 与 `sha256`，把它写进 `sources[].resource` 与 `sources[].id`。
2. 决定落在哪个目录：`concepts/`（原理与设计）、`entities/`（平台/产品/组织）、`patterns/`（可复用做法）、`synthesis/`（跨笔记比较与结论）。
3. 写笔记：标题即文件名；正文里引用的每个事实都要能追到 `[^id]`。
4. 加互链：同主题至少一条双向链接。矛盾要显式写 `x-kc-contradicts`，不要藏进正文的语气里。
5. 更新 `index.md`。
6. 跑 `kn lint --vault <vault> --strict`，直到退出码 `0`。

## 边界

- 不许改 `raw/`。
- 不许把 `index.md` 或 `wiki/**/index.md` 写成带 frontmatter 的形式（保留文件规则不同，见 `spec/03-domain-model.md`）。
- 编译不是"摘要生成"：一篇笔记的价值在于它能被链接、被搜索到、被体检，而不是它读起来顺。
