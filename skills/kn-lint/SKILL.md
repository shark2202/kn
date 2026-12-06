---
name: kn-lint
description: 用六组信号体检知识库，读懂两条健康线与 not_implemented 的含义。
version: 1.0.0
tool: kn
applies_to: 每次编译之后、每次提交之前、用户问"这个库健康吗"
triggers:
  - 体检
  - lint
  - 检查知识库
  - 健康
  - 未索引
  - 孤儿笔记
tags:
  - 体检
  - lint
  - 健康线
requires: ">=0.2.0"
references:
  - references/signals.md
---

# 体检（lint）

## 什么时候用

编译完 `wiki/` 之后**必须**跑一次；用户问"库健康吗/有没有断链"时跑；提交前当门禁用。

## 怎么做

```bash
kn lint --vault <vault>            # 人读
kn lint --vault <vault> --json     # 机器读，字段稳定
kn lint --vault <vault> --strict   # 连告警一起算失败
```

退出码就是结论：`0` 通过、`1` 有发现、`2` 用法或 IO 错误（例：路径不是 vault）。**不要**解析人读输出判断成败，用退出码。

## 两条健康线，别混为一谈

| 线 | 含义 | 是什么坏了 |
| :--- | :--- | :--- |
| `is_healthy` | 破链、表格管道符、缺 frontmatter、schema 违规 | **这份知识库坏了** |
| `strict_passed` | 上面 + 孤儿、未进索引、悬空脚注、过期、日志顺序 | **这份知识库没人维护** |

CI 里 `is_healthy` 必须红；`strict_passed` 可以先告警——但不要因此把 `--strict` 从流程里删掉。

## 怎么读 not_implemented

报告里的 `not_implemented` 列出了**本引擎没做的检查**（例如 `stale_syntheses`、`unlinked_mentions`）。
它是"没检查"，不是"检查通过"。汇报时要说"这些项未检查"，不能说"这些项没问题"。

逐条信号的修法见 `references/signals.md`。

## 边界

- 只看 `wiki/**` 的概念笔记；根文件和 `raw/**` 不参与 concept 校验。
- 代码块（围栏与行内）里的 `[[...]]` 不算链接。
- 不检查缩进式代码块里的链接——那会误报。
