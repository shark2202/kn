---
name: kn-ingest
description: 把外部材料抽进 raw/，靠 SHA-256 去重，保证证据层只进不改。
version: 1.0.0
tool: kn
applies_to: 用户给了一份文档、网页、笔记，要求"收进知识库"
triggers:
  - 摄入
  - ingest
  - 收进知识库
  - 加进 vault
tags:
  - 摄入
  - 证据层
  - raw
requires: ">=0.2.0"
---

# 摄入（raw/ 层）

## 什么时候用

用户说"把这份材料收进库里""加进 vault""ingest 一下"，或者你在编译前需要先把证据落盘。

## 怎么做

1. **先查重，再落盘。** 直接跑：

   ```bash
   kn ingest <文件或目录> --vault <vault> --json
   ```

   `written` 非空表示新写入；`cached` 非空表示同一 `sha256` 之前已经落过盘，**不要**加 `--force`。
   重复摄入是这类库的头号噪声源：同一份材料被编两次，库里就会出现两篇措辞不同、结论不同的"当前"。

2. **读 `raw/<标题>.md` 的头部。** 每份证据的正文开头记录了 `source` 文件名与 `sha256`，这是它与原件的绑定关系，编译时要在 `sources[].resource` 里指回来。

3. **绝不修改 `raw/`。** 证据层只进不改。发现原文有错？
   - 要更正事实 → 写 `wiki/` 里的当前认知（并用 `x-kc-contradicts` 指回旧说法）；
   - 要留存更正记录 → 新建一份带日期的说明，不要改原文件。

## 边界

- 只支持 `.md` / `.markdown` / `.txt` / `.html` / `.htm`。**不支持** PDF、PPTX、DOCX、XLSX —— 请让用户先导出成 Markdown 或纯文本。
- 显式点名一个不支持的文件会**失败**（退出码 `2`），不会静默跳过；批量扫描目录时遇到不支持的类型只记录在 `skipped` 里。
- 不出网：`kn` 不接受 URL，请用户先把网页存成本地文件。

## 验收

`kn lint --vault <vault>` 仍然 `is_healthy`（raw/ 不参与 concept 校验，但它的链接如果写错会算破链）。
