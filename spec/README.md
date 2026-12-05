# spec/ — 需求-设计链

这是 `kn` 的**产品规格**，与 `docs/` 分开：

| 目录 | 是什么 | 会不会腐坏 |
| :--- | :--- | :--- |
| `spec/` | 产品需求与契约（**唯一的需求事实源**） | 不腐坏：由 `cargo test --test traceability` 钉住 |
| `docs/` | 上游调研、实现设计、对拍实测 | 会腐坏：靠人读 |

## 怎么读

```
spec/01-product.md        产品是什么、对等谁（映射表：上游 10 个能力 → 26 条需求）
spec/02-requirements.md   需求为什么是这些（五种腐坏 → 需求组）
spec/03-domain-model.md   领域模型与 9 条不变量
spec/04-interfaces.md     对外契约（CLI / JSON / 编译 / 分享顺序 / 离线）
spec/05-traceability.md   ← 生成的矩阵，勿手改
spec/requirements.yaml    ← 唯一的需求台账（结构化）
```

## 三种状态，没有第四种

| 状态 | 含义 | 判据 |
| :--- | :--- | :--- |
| `implemented` | 有实现且被测试钉住 | 至少一个真实测试引用 |
| `designed` | 契约已冻结，实现留给 agent | 契约文本 + `why_not` |
| `deferred` | 明确不做，并写明何时才做 | `why_not` |

一条需求如果既不在实现里、也不在"已设计"或"显式推迟"里，**等于被悄悄丢掉**——门禁会红。

## 门禁（三个方向）

```bash
cargo run --bin trace -- --check     # 校验（CI 用）
cargo run --bin trace -- --write     # 重新生成 05-traceability.md
cargo test --test traceability       # 同上，作为测试
```

- **正向**：每条需求 → 真实的设计符号（`src/*.rs::symbol`）或提及它 id 的文档；`implemented` 还必须 → 真实测试
- **反向**：每个测试 → 某条需求（否则 "untraced test"），唯一豁免是门禁自身
- **横向**：每个需求 id → 必须出现在 `02-requirements.md` 里（叙述不能悄悄漏掉一条）

## 当前状态

不在这里写数字——数字由 `trace --write` 生成在 [`05-traceability.md`](05-traceability.md)
首行，写在这里就会漂移且不会变红。想知道现状，看那个文件，或跑：

```bash
cargo run --bin trace -- --check
```
