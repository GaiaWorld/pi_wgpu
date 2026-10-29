# device-current-compat · 预期调用链（L7）

> 本册由 **dev-design-lite** 生成并受其门禁管理——变更请在该技能流程内进行（门禁确认后落盘），勿就地改。

> 精简档：契约住 `src/entry/mod.rs` 壳注释；本册只落调用链与实现切片。

~~~mermaid
sequenceDiagram
  participant U as 外部集成方
  participant D as Device（壳）
  participant C as context（芯）
  U->>D: unmake_current()
  D->>C: let_go()
  Note over C: 无持有层时幂等空操作
  C-->>U: 返回
  U->>D: make_current()
  D->>C: attach()
  Note over C: 建立/校验附着后立即归还附着层
  C-->>U: 返回
~~~

## 调用链

| 行为 | 节点序列 | 路径（成功 · 失败 · 降级） |
|---|---|---|
| 让出当前线程 | Device::unmake_current → entry_inner::device_unmake_current → context_inner::let_go_impl | 成功=无持有层空操作/末层解绑；失败=无（幂等）；降级=single_thread/web 恒空操作 |
| 确立当前线程可附着 | Device::make_current → entry_inner::device_make_current → context::attach → context_inner::attach_impl | 成功=附着建立/校验后归还；失败=附着不可用断言（与 with_gl 同口径）；降级=single_thread/Web：无锁步直接绑定、交还为编译期空操作，返回后仍保持当前线程绑定（单线程合同无争用） |

## 实现切片

| 序号 | 行为（端到端） | 触及的壳 | 前置 | 验什么 |
|---|---|---|---|---|
| 1 | 方法可见且编译通过 | entry::Device（mod.rs） | 无 | 外部集成调用点无缺方法错误 |
| 2 | 让出幂等 | Device::unmake_current + entry_inner | 1 | 重复调用不 panic、不改配置 |
| 3 | 附加入口不持有 | Device::make_current + entry_inner | 1 | 调用后主线程资源创建不阻塞；既有单测全绿 |
