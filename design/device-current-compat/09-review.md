# L9 轻审报告（design-lite）

> 审校=无对话历史子代理（只读）；审后主上下文回改并复验。

**结论**：放行（R5 / R7 原判 FAIL 已闭合）

| 检查 | 初判 | 处置 |
|---|---|---|
| R1 需求可测且含来源，问题册无方案名词 | PASS | — |
| R2 契约含语义/失败后状态/可见性/不做什么 | PASS | — |
| R3 实现与壳注释、调用链一致 | PASS | — |
| R4 无新增锁/共享态，形态退化同 with_gl | PASS | — |
| R5 测试与编译证据充分 | FAIL | 补 `let_go_unattached_noop_test`；GL 全链用例加「attach 返回即归还 / 让出幂等」断言；补 single_thread 编译证据 |
| R6 文档与实现一致 | PASS | api.md 增补 single_thread/Web 绑定例外说明 |
| R7 无漂移/旧语义残留/漏登记 | FAIL | 修正 call-chain 降级列、壳注释、notes、documents/design.md；补 status/changes/本报告 |

## FAIL 明细与收口

| 条目 | 问题 | 收口 |
|---|---|---|
| R5 | 兼容入口无测试引用；41 passed 为改动前旧套件；幂等/不残留持有无证据 | `src/context/context_inner.rs` 新增 `let_go_unattached_noop_test`；`gl_full_chain_test` 首附后断言 `HELD==0` 并连调两次 `let_go_impl`；`cargo check --features single_thread --all-targets` 通过 |
| R7-1 | single_thread/Web 的 release 为编译期空操作，make_current 返回后仍保持线程绑定，与壳「不建立跨调用持有」表述冲突 | 壳注释、call-chain 降级列、notes 增补「单线程合同下绑定保持、无争用」；默认形态仍在末层释放时解绑 |
| R7-2 | status 仍 L7；09-review 缺失；changes 无 L7/L9 行 | 已补本报告，status→已完成，changes 追加两行 |
| R7-3 | documents/design.md 仍写「搬运：make_current / unmake_current」 | 改为「绑定/解绑在 with_gl 的 claim/release 内；Device 兼容入口仅校验/让出」 |

## 复验

- `cargo test --lib`：42 passed / 0 failed / 1 ignored。
- `cargo check --all-targets`：Finished（0 错误）。
- `cargo check --lib --target wasm32-unknown-unknown`：Finished（0 错误）。
- `cargo check --features single_thread --all-targets`：Finished（0 错误）。
