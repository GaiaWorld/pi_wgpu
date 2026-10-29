# device-current-compat 设计索引（design-lite）

> 本册由 **dev-design-lite** 生成并受其门禁管理——变更请在该技能流程内进行（门禁确认后落盘），勿就地改。

**恢复入口**：`index/status.md` 的 `当前阶段` 格。

## 登记分册（index/）
| 分册 | 内容 |
|---|---|
| [index/status.md](index/status.md) | 状态表（模式/当前阶段/最后更新） |
| [index/glossary.md](index/glossary.md) | 词汇表 |
| [index/changes.md](index/changes.md) | 变更日志 |

## 内容分册
| 分册 | 内容 | 阶段 |
|---|---|---|
| [00-context.md](00-context.md) | 地形/素材/来源 | L0 |
| [01-requirements/problem.md](01-requirements/problem.md) | 问题与范围 | L1 |
| [01-requirements/needs.md](01-requirements/needs.md) | 需求条目 | L1 |
| [01-requirements/flow.md](01-requirements/flow.md) | 业务流程图 | L1 |
| [01-requirements/notes.md](01-requirements/notes.md) | 非功能/未决/澄清 | L1 |
| [07-design/call-chain.md](07-design/call-chain.md) | 预期调用链 + 实现切片（精简档） | L7 |
| [09-review.md](09-review.md) | L9 轻审报告 | L9 |

> L5 跳过：无新依赖 / 无新语言。L7 精简档：契约下沉 `src/entry/mod.rs` 壳注释，本册只落调用链与切片。
