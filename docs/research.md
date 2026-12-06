# 深度调研：GoogleCloudPlatform/knowledge-compiler

调研对象：`https://github.com/GoogleCloudPlatform/knowledge-compiler`，commit `8d6e9e0`（2026-12-03，版本 v1.3.2，Apache-2.0）。

## 0. 调研边界（先说清楚我看了什么、跑了什么、没碰什么）

| 做了什么 | 覆盖程度 |
| :--- | :--- |
| 通读 `README.md` / `skills/*/SKILL.md` / `skills/ingest/references/{okf_spec,compiler_protocol}.md` / `Makefile` / `pyproject.toml` / `plugin.json` / `hooks.json` | 完整 |
| 精读 `scripts/okf.py`（4,010 行）与 `scripts/vault_lint.py`（3,709 行）的关键函数：`split_frontmatter`、`derive_trust_tier`、`is_stale`、`resolve_okf_path`、`validate_okf_concept`、报告装配与信号计算 | 语义层完整，YAML 解析器内部实现只读了结构 |
| **实跑**其 `vault-lint`，对官方 `examples/starter-vault` 与我自己构造的缺陷库取 `--json` 报告 | 实跑，数字见 §5 |
| **实跑**其自带测试套件 `python3 -m unittest discover -s tests` | 实跑：185 tests / 22s / 1 failure + 1 error（见 §6.4） |
| `scripts/vault_graph.py`（9,505 行）、`sync_patterns.py`、`vault_correct.py`、`analyze_trace.py` | 只看了入口参数与职责，未逐行审  |
| 上游 OKF 规范仓库 `open-knowledge-format`、Antigravity 插件生态 | **未调研**，本文对 OKF 规范的描述全部来自其仓库内的二手摘要 |

一句话定位：**它是一个「让 AI agent 跨会话记住事情」的本地知识库编译器**——把 deck/PDF/Office/网页/会话转成一套纯 UTF-8 Markdown 的、有类型、有信任层级、可 lint 的 wiki，并配一个 3D 图查看器。不依赖云、不需要 API key。

## 1. 它真正解决的是上下文工程问题，不是"笔记软件"问题

README 的自述很直白：100 页 deck 塞进对话会撞上下文上限，表格和图在切块时丢信息，上次想明白的结论换个会话就没了。它的答案不是"更好的检索"，而是**预编译**：

> 把"每次问答都要现场读原始材料"换成"事先编译成一份小而有序的结构"，agent 只需读一个约 500 token 的根 `index.md`，然后沿 1 跳 / 2 跳链接往下走。

这就是 Andrej Karpathy 那个 "LLM-Wiki" 类比：**Obsidian 是 IDE，LLM 是维护程序员，Markdown wiki 是持久代码库**。它的所有机制——lint、审计日志、不可变的 `raw/`、类型化 frontmatter——都是为了把"wiki 被 agent 持续改写"这件事变得**可检查**。这是它与 Obsidian/RAG/向量库最本质的差别：它假设写者是 LLM，写者会犯错，所以需要编译器级别的约束。

## 2. 仓库解剖

| 维度 | 事实 |
| :--- | :--- |
| 语言/运行时 | Python ≥3.10（实测 3.9.6 也能跑），唯一必需依赖 `pyyaml`；`[extract]` 额外依赖 python-pptx / pypdf / python-docx / openpyxl |
| 代码体量 | `scripts/` 约 **32,448 行**、20 个模块（含 `hooks/`） |
| 最大的三个文件 | `vault_graph.py` 9,505 / `okf.py` 4,010 / `vault_lint.py` 3,709 |
| 对外接口 | `pyproject.toml` 暴露 **12 个 console script**：`vault-init/-extract/-lint/-correct/-query/-sync-patterns/-sanitize-check/-analyze-trace/-wikiskill-eval/-hooks/-graph`、`kc-install-plugin` |
| Agent 接口 | **10 个 `skills/*/SKILL.md`** + 1 条 `rules/AGENTS.md`（渐进披露规则） |
| 插件形态 | `plugin.json`（agent-plugins 1.0 schema）+ `sidecars/vault_graph/`（Node `launcher.mjs` 拉起 Python 服务）+ `hooks.json`（3 个 hook，**全部 `"enabled": false`**） |
| 测试 | 13 个 `test_*.py`，共 185 个用例 |
| 标准 | 自研 **OKF v0.3**（含 v0.2 向后兼容），doc 里给出了 §4–§12 的章节号引用 |
| 样例 | `examples/starter-vault/`：32 个 md、21 篇 wiki 笔记，0 lint 问题 |

注意它的**分层**：真正的逻辑在 `scripts/`（可单测、确定性），`skills/*.md` 只是给 agent 的流程说明书。这条界线划得很清楚——确定性归 Python，判断归模型。

## 3. 四个设计内核

### 3.1 四层拓扑：证据不可变，知识可重写

```
index.md / log.md / purpose.md     ← Layer 0：入口 + 审计 + 目的（渐进披露锚点）
raw/                               ← Layer 1：原始证据，ingest 后永不修改
wiki/{sources,entities,concepts,synthesis,patterns}/  ← Layer 2：编译产物
.ingest_cache.json                 ← SHA-256 去重缓存
```

关键在于**写权限的方向是单向的**：证据只进不改，知识可以反复重写。于是"事实变了"这件事可以安全处理——改 `wiki/` 里的当前认知，历史原文原样保留。`/vault-correct` 那条 "tri-state fact sweep"（更新规范笔记、把散落的重述改成链接、不动历史源）就是靠这个拓扑才成立。

### 3.2 认知信息进 frontmatter，而不是散在正文里

每篇笔记的 YAML 头部不是一个"元数据垃圾桶"，而是一小组**可机检的认识论断言**：

```yaml
type: concept                     # 必填，缺失直接 error
status: stable | draft | deprecated
superseded_by: /wiki/...          # 仅当 deprecated 才有意义
sources: [{id, resource, author}] # 脚注 [^id] 必须能解析到这里
generated: {by: <actor>, at: <RFC3339>}
verified:  [{by: human:alice, at: ...}]
stale_after: <RFC3339>
x-kc-corroborates / complements / extends / contradicts / supersedes
```

其中 `x-kc-*` 五类**认识论边**是最有个性的设计：普通 wiki 只有"链接"（相关），它区分"这篇佐证/补充/延伸/反驳/取代那篇"。矛盾因此变成一等公民——`contradicts` 是显式声明，不是藏在正文里的含糊表述。

### 3.3 信任分层靠时间戳，不靠声明（最值得抄的一条）

三档信任 `unverified / machine-confirmed / human-reviewed`，判定规则只有一条硬门槛：

> 一个 `verified` 事件只有在 `verified[].at >= generated.at` 时**才算数**（OKF v0.3 §5.3）。

含义：别人上周验过、但这份笔记是今天重新生成的，那个"已验收"就作废了。等价于**把验证绑定到内容版本**，而不是绑定到文件名。这条规则用两个时间戳就堵住了"改完内容忘了重新验"这个最常见的知识库腐坏路径。

配套还有 `is_stale()` 的 **fail-closed**：`stale_after` 解析不出来时，判定为**已过期**而不是"新鲜"。方向选对了——无法判定时，宁可误报过期。

### 3.4 认识论边界用退出码和 JSON 表达

`vault-lint` 有 `is_healthy`（硬错误：破链、表格管道符、缺 frontmatter、schema 违规）与 `strict_passed`（再加上孤儿、未进索引、脚注悬空、过期）两级，把"能编译"和"维护得好"分开。CLI 退出码固定 `0/1/2`，`--json` 给出稳定字段。这使得它可以当 CI 门禁用，而不是只能给人看。

## 4. 可复用的工程手法（与我自己的实现对照）

| 手法 | 上游做法 | 为什么值得抄 |
| :--- | :--- | :--- |
| frontmatter 硬上限 | 16 KiB 并且**禁止 YAML anchor/alias/tag** | PyYAML 会展开 alias，一个 16 KiB 的 billion-laughs 就能吃满内存。我照做了（`spec.parse_yaml_block`） |
| 零依赖 YAML 回退 | 自写纯 stdlib 解析器，要求与 `yaml.safe_load` **行为对齐** | 为了让 `agy plugin install` 后不装任何 pip 包也能跑。代价是 4000 行里大半在写 YAML——我判定不值得复刻，直接用 pyyaml |
| 无 churn 哈希 | `canonical_content_hash`：只在语义变化时写盘，`--fix` 不会把 `updated:` 刷爆 | 幂等修复的前提。我的实现没有 `--fix`，因此不需要 |
| PUA sentinel 掩码 | 用私用区字符把代码块/行内代码"涂抹"掉再扫链接，修复后原样还原 | 保留了原始偏移量，能就地改文本。我只做了"等长空格掩码"，因为我不改文本，只需不改写 |
| 内存 BM25 | `k1=1.5 b=0.75`，多字段加权 title 3.0 / aliases 2.5 / tags 2.0 / headings 1.5 / body 1.0，**不落任何索引文件** | 几百到几千篇的体量下，索引是纯粹的复杂度负担。我照搬了这套权重 |
| 离线门禁 | 一个测试 monkeypatch `socket.socket` 让任何联网直接抛错，跑遍 5 条主命令 | 这是把"本地优先"从口号变成可执行判据的少数正确做法 |
| 只读挂载兼容 | `install_plugin.py` / `vault_hooks.py` 处理 Marketplace 挂载的 `EROFS`，把用户级覆盖写到 `kc-user-*` | 真实分发环境（agent 插件市场）才会有的约束 |
| hook 默认全关 | 3 个 lifecycle hook 的 `"enabled"` 都是 `false`，要显式 `vault-hooks enable` | 默认不写用户机器、不读用户日志。正确的默认值 |

## 5. 我独立复现的数字

我没有采信 README 的表格，而是直接跑它的 linter 取 JSON（`vault-lint --json`），并用我自己的独立实现再跑一遍对拍。

> 下表是 2026-12 在其 commit `8d6e9e0` 上的实测记录。**本仓库不再分发上游的样例库与报告快照**
> （它们 Apache-2.0，本仓库已改为纯 MIT），所以这些数字无法从本仓库复跑——需要自行 clone 上游，
> 见 `docs/parity.md` §3。

| 指标 | 上游 linter | 我的实现（`kn`） |
| :--- | ---: | ---: |
| markdown 文件 / wiki 笔记 | 32 / 21 | 32 / 21 |
| 破链 / 表格管道符 / 缺 frontmatter / schema 错误 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| 信任分层 unverified / machine / human | 20 / 1 / 0 | 20 / 1 / 0 |
| 认识论边 corroborates / complements / extends / contradicts / supersedes | 8 / 39 / 8 / 1 / 1 | 8 / 39 / 8 / 1 / 1 |
| `is_healthy` / `strict_passed` | true / true | true / true |

在**故意塞了 8 类缺陷 + 1 篇健康对照**的构造库上，两边同样逐字段一致（含错误消息文本，细节见 `docs/parity.md`）。也就是说：README 里那些数字是真的，不是手填的乐观值——至少 lint 这一层是。

顺带说明一个口径差异：README 说 starter vault 有 "434 个笔记间相对 Markdown 链接"，我数到 **435 处链接出现**，但去重后的**节点对边数是 295**。这两个数不矛盾，它们量的不是一回事——README 计出现次数，我的图计去重后的边。看数字时先看口径。

## 6. 我看到的弱点与风险

### 6.1 信任层是自证的，没有任何密码学成分

`human-reviewed` 的判据是 frontmatter 里 `by: "human:alice"` 这个**字符串前缀**。仓库里没有任何签名/密钥/公证机制（`grep` 全仓：`hmac` 只用于本地图服务端比对 Bearer token，没有 Ed25519/GPG/任何 attestation）。任何能写 vault 的进程都能自称已被人工验收。

这在"单机、单用户、agent 自己维护"的定位下是**可接受的设计取舍**——它的确挡住了"忘了重验"这类无意识腐坏。但只要 vault 进入多人/多 agent 共享场景（README 已经提到 team patterns 仓、Git sync hook），这一层就退化成自觉遵守。**共享场景下不该把它当安全边界用。**

### 6.2 确定性只覆盖一半，知识内容本身不可复现

能保证确定性的：init / extract / lint / query / graph / correct。不能的：**编译（raw→wiki）与 distill（会话→wiki）是 agent 按 `SKILL.md` 现场写出来的**。

后果是：同一份 PDF 编译两次，得到的 wiki 文本可能不同；`make test` 全绿并不能说明"这个 vault 的内容是对的"。这是它设计上的自觉取舍（判断归模型），但意味着**任何"内容正确性"的保证都得另建**（它自己用 lint + 脚注 + 信任层做弱代理）。别把它当成编译器——它是"给编译动作提供约束和体检的脚手架"。

### 6.3 单体文件过大，审计成本高

`vault_graph.py` 9,505 行、`okf.py` 4,010 行。图查看器里同时有 HTTP 服务、CSP 策略、鉴权、Mermaid→SVG 渲染器、导出器。要审"它会不会读我别的文件"就得翻完近一万行。这不是 bug，但它是"能被信任"的成本项。

### 6.4 macOS 上的 symlink 盲区（我实测到的两个红）

在其仓库根实跑自带测试套件：**185 tests / 22.0s / 1 failure + 1 error**，两条都是同一个根因——macOS 默认 `TMPDIR` 在 `/var/folders/...`，而 `/var` 是指向 `/private/var` 的符号链接：

- `test_graph_cache_and_edges`：断言临时导出路径 startswith `Path(tempfile.gettempdir()).resolve()`——一边 resolve 了一边没有，必然不等。
- `test_v11_features`：`_resolve_proposal_dir` 拒绝"symlinked ancestor"，于是把 `/var` 当成可疑祖先，直接抛 `ValueError`。

CI 大概率只在 Linux 跑（`/var` 不是 symlink），所以这是**平台相关的测试盲区**，不是产品缺陷。但它提醒一件事：**"根目录 resolve 与否"是这类工具的经典坑**——我自己的实现第一版就踩了同一个坑（`Vault` 未 resolve 根，`relative_to` 全部静默失败，导致一个临时目录里的 vault 被读成 0 篇笔记）。修法是一行 `Path(root).resolve()`，并在测试里用 `tempfile` 建库（否则永远测不出来）。

### 6.5 README 的数字靠人工维护

"21-note / 434 links / 10 Mermaid 图 / 33 张 GFM 表格"这类统计写在 README 正文里，仓库里没看到生成它们的脚本或门禁。实测 435 处链接、21 篇笔记——大体可信，但这种数字会随时间漂移，且**漂移时不会有任何东西变红**。（我早期用对拍快照钉住这类数字，后来为了纯 MIT 移除了快照——现在只剩 live 对拍，需要 upstream clone。）

## 7. 结论：抄什么、不抄什么

**值得抄的（我抄了）**

1. `raw/` 不可变 + `wiki/` 可重写的四层拓扑，以及 `index.md` 作为渐进披露锚点。
2. 时间戳门控的信任分层（`verified[].at >= generated.at`）+ `stale_after` 的 fail-closed。
3. 全部可判定的 lint 信号：破链/wanted_pages、表格管道符不变量、孤儿、索引覆盖、脚注解析、认识论边计数。
4. 确定性退出码 0/1/2 与稳定 JSON 字段（当 CI 门禁用）。
5. 内存多字段 BM25（零索引文件）。
6. 16 KiB frontmatter 上限 + 禁 anchor/alias。
7. 零外部请求的交互式 HTML 导出。

**我没抄的（及理由）**

1. 自写 stdlib YAML 解析器 —— 4,000 行里大半是为"安装后零依赖"服务的，我宁可声明一个 `pyyaml` 依赖（见 `docs/design.md`）。
2. `--fix` / PUA sentinel 就地改写 —— 写路径是风险与复杂度的主要来源；我的引擎只读，修由人或 agent 做。
3. 会话蒸馏、DIFF 修正、team patterns 分享、trace 聚类评估 —— 这些是**判断型**能力（`/distill-session`、`/vault-correct`、`/wikiskill`），本来就该由 agent 按说明书做，不该塞进确定性引擎。
4. 3D WebGL 查看器 —— 9,505 行换一个好看；我导出 150 KB 的 2D canvas 单文件，够用来定位笔记。
5. Office/PDF 抽取 —— 需要四个第三方依赖，且 pdf 版面问题无解；让用户先导成 Markdown 更诚实。

**一句话**：这个项目最有价值的不是那 3 万行代码，而是它把"LLM 维护的知识库"里最容易腐坏的几处（验证时效、矛盾、过期、孤儿、断链）**变成了可机检的判据**。代码可以更小，那套判据值得原样搬走。
