# frontmatter 模板（OKF v0.3）

```yaml
---
title: "规范标题"
type: concept            # 必填；也可 entity / source-summary / synthesis / pattern / teleology
description: "一句话说清这篇讲什么"
status: stable           # draft | stable | deprecated（缺省视为 stable）
superseded_by: "/wiki/concepts/新版本.md"   # 仅当 status: deprecated 时使用
stale_after: "2026-06-01T00:00:00Z"         # 可选；过了这天判为过期
tags:
  - 域/子域
sources:
  - id: brief                                # 正文用 [^brief] 引用
    resource: "/raw/brief.md"                # 前导 / = 从 bundle 根解析
    title: "原始材料标题"
generated:
  by: "agent-name/1.0"                       # <tool>/<ver> 形式
  at: "2026-01-01T00:00:00Z"
aliases:
  - "常用别名"
x-kc-complements:
  - "[[另一篇笔记]]"
---
```

## 字段判据速查

| 字段 | 判据 | 破了会怎样 |
| :--- | :--- | :--- |
| `type` | 非空字符串 | `conformance_errors`（硬错误） |
| `sources[].resource` | 路径能解析（前导 `/` 从 bundle 根） | 警告，编译时容易漏 |
| `sources[].id` | 与正文 `[^id]` 对应 | `dangling_footnotes` + `conformance_errors` |
| `generated.at` | RFC 3339 且带偏移 | 信任门控失效（无法比较） |
| `verified[].at` | **必须晚于 `generated.at`** | 该验收不算数，记为 `stale_verification_notes` |
| `stale_after` | 可解析；解析不出即判过期 | `stale_notes` |
| `x-kc-*` | 五类之一：corroborates / complements / extends / contradicts / supersedes | 拼错则只是普通字段，不产生边 |

## 日期格式

- 只用日期：`2026-01-01`（视为 UTC 零点）
- 完整时间戳：`2026-01-01T00:00:00Z` 或 `+08:00`
- **不带时区的时间戳在 v0.3 里不算数**（`verified.at` 会被忽略）
