# device-current-compat · context（L0）

> 本册由 **dev-design-lite** 生成并受其门禁管理——变更请在该技能流程内进行（门禁确认后落盘），勿就地改。

> 事实层：不随 L1/L5 返工作废。

## 地形
- 项目：E:\Rust\PI_PI\pi_wgpu（Rust 库 crate pi_wgpu 0.4.1，v4 分支）。
- 壳芯惯例：src/<mod>/mod.rs 公开壳（契约注释 + 单句委托）+ *_inner.rs 实现芯；壳头注释标「设计：<slug>」。
- 现有上下文面：Adapter::unmake_current（src/entry/mod.rs:445）→ context::let_go；驱动调用统一经 context_inner::with_gl（claim_and_attach → f → release_one_layer）。
- 关键事实：v4 的 attach 只在单次调用内持有，调用返回即归还（context_inner::attach_impl:329-339）。
- 旧实现（pi_wgpu 0.3.7，registry）Device 有 make_current/unmake_current（wgc/device.rs:229/233），语义为持久绑定。

## 素材
- 外部集成方 pi_export：crates/base/src/export.rs:427 device.unmake_current()、:439 device.make_current()；两处均位于 cfg(all(feature="pi_js_export", not(target_arch="wasm32")))，且 pi_js_export 在 default features。
- 解析链：PiRenderDevice Deref → pi_render::rhi::device::RenderDevice(pub Share<wgpu::Device>) → wgpu::Device（= pi_wgpu Device）。
- pi_export 当前依赖 pi_wgpu 0.3（Cargo.toml:62），根 [patch.yn] 指向 ../pi_wgpu_ai；尚未切到本仓 v4。

## 来源
- 对话：用户要求「加 Device 兼容方法」，并在语义选择中拍板 A（每次调用附着校验、不持久持有）。
- 文件：src/entry/mod.rs、src/context/context_inner.rs、pi_export/crates/base/src/export.rs、registry pi_wgpu-0.3.7/src/pi_wgpu/wgc/device.rs。

## 待验证
| 待验证项 | 归属 | 影响结论 | 何时解决 |
|---|---|---|---|
| pi_export 切换到本仓 v4 的完整编译 | 外部集成 | 本设计只保证方法存在与语义；其余 0.3→0.4 差异另批 | 用户切换依赖时 |
