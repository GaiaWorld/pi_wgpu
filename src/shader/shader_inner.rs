// 设计：pi-wgpu-rebuild
//! shader 芯：naga 转译（源→校验→IR）+ 反射登记 + 按入口出码（glsl-out）。
//! 错误处理（错误纪律）：解析/校验/出码失败=短错误码上递；诊断原文走 log::error!。
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use naga::AddressSpace;

use crate::binds::SlotTable;
use crate::entry::{PipelineLayout, ShaderModule};
use crate::shader::{BindingKind, CompiledEs300, EmittedStage, RefEntry, ReflectionTable, ShaderErr, ShaderIr};
use crate::types::{Label, ShaderSource};

/// 槽键打包（与 binds 同式：set 高 16 位/binding 低 16 位）。
fn pack(group: u32, binding: u32) -> u32 {
    (group << 16) | (binding & 0xFFFF)
}

/// 源文本哈希（复用键；同源同键）。
fn hash_text(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// 校验一模块并取信息（失败=log 诊断 + 上递码）。
fn validate(
    module: &naga::Module,
    label: Label<'_>,
    what: &str,
) -> Result<naga::valid::ModuleInfo, ShaderErr> {
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::default(),
        naga::valid::Capabilities::default(),
    )
    .validate(module)
    .map_err(|e| {
        log::error!(
            "shader {:?} label={label:?} what={what}: {e:?}",
            ShaderErr::Validate
        );
        ShaderErr::Validate
    })
}

// // 设计预期（伪码·示意·非唯一实现）：
// // / 本地阶段词汇→naga 侧（desc-align-wgpu25 实现批：公开面不泄 naga，映射收敛于此）。
// impl From<crate::types::ShaderStage> for naga::ShaderStage {
//     fn from(s: crate::types::ShaderStage) -> Self {
//         match s {
//             crate::types::ShaderStage::Vertex => Self::Vertex,
//             crate::types::ShaderStage::Fragment => Self::Fragment,
//         }
//     }
// }

// 1. WGSL：前端解析校验（错误=emit_to_string 记 log 后上递 ParseWgsl）→ 校验取信息。
// 2. GLSL：按阶段单源前端解析校验（语法错=上递 ParseGlsl，诊断记 log；defines 逐对注入 naga 预处理）。
// 3. 成功：源文本哈希=复用键；一/多个 IR 入产物；不产出失败源。
pub(crate) fn compile_impl<'a>(
    s: &ShaderSource<'a>,
    l: Label<'a>,
) -> Result<CompiledEs300, ShaderErr> {
    match s {
        ShaderSource::Wgsl(w) => {
            let module = naga::front::wgsl::parse_str(w).map_err(|e| {
                log::error!(
                    "shader {:?} label={l:?}\n{}",
                    ShaderErr::ParseWgsl,
                    e.emit_to_string(w)
                );
                ShaderErr::ParseWgsl
            })?;
            let info = validate(&module, l, "WGSL")?;
            Ok(CompiledEs300 {
                hash: hash_text(w),
                modules: vec![ShaderIr { module, info }],
            })
        }
        ShaderSource::Glsl {
            shader,
            stage,
            defines,
        } => {
            let ir = parse_glsl(shader, (*stage).into(), defines, l)?;
            let mut h = DefaultHasher::new();
            shader.hash(&mut h);
            Ok(CompiledEs300 {
                hash: h.finish(),
                modules: vec![ir],
            })
        }
    }
}

/// GLSL 单段：前端解析（defines 注入预处理；错误=上递 ParseGlsl，诊断记 log）→ 校验。
fn parse_glsl(
    code: &str,
    stage: naga::ShaderStage,
    defines: &[(&str, &str)],
    label: Label<'_>,
) -> Result<ShaderIr, ShaderErr> {
    let mut front = naga::front::glsl::Frontend::default();
    let mut opts = naga::front::glsl::Options::from(stage);
    for (k, v) in defines {
        opts.defines.insert((*k).to_string(), (*v).to_string());
    }
    let module = front.parse(&opts, code).map_err(|es| {
        log::error!(
            "shader {:?} stage={stage:?} label={label:?}: {es:?}",
            ShaderErr::ParseGlsl
        );
        ShaderErr::ParseGlsl
    })?;
    let info = validate(&module, label, "GLSL")?;
    Ok(ShaderIr { module, info })
}

/// 从模块收集反射条目（去重；不支持类型=上递 UnsupportedBinding）。
fn collect_entries(module: &naga::Module, out: &mut Vec<RefEntry>) -> Result<(), ShaderErr> {
    for (_h, gv) in module.global_variables.iter() {
        let Some(rb) = gv.binding else { continue };
        let kind = match gv.space {
            AddressSpace::Uniform => BindingKind::UniformBuffer,
            AddressSpace::Handle => match module.types[gv.ty].inner {
                naga::TypeInner::Image { .. } => BindingKind::Texture,
                naga::TypeInner::Sampler { .. } => BindingKind::Sampler,
                _ => {
                    log::error!(
                        "shader {:?} set={} binding={}",
                        ShaderErr::UnsupportedBinding,
                        rb.group,
                        rb.binding
                    );
                    return Err(ShaderErr::UnsupportedBinding);
                }
            },
            _ => continue,
        };
        if !out
            .iter()
            .any(|e| e.group == rb.group && e.binding == rb.binding)
        {
            out.push(RefEntry {
                group: rb.group,
                binding: rb.binding,
                kind,
                name: gv.name.clone().unwrap_or_default(),
            });
        }
    }
    Ok(())
}

// 设计预期（伪码·示意·非唯一实现）：
// 1. 遍历产物的绑定资源表 → 填 (set,binding)↔类别/名 入登记（挂在 module 内）。
// 2. 交集原则：消费侧一律按块索引寻址，不按名字符串查询。
// 3. 与 layout 逐条对表：源缺/多绑定=Err(LayoutMismatch)，模块与表保持调用前原状。
pub(crate) fn register_impl(
    m: &mut ShaderModule,
    p: &PipelineLayout,
    b: &CompiledEs300,
) -> Result<(), ShaderErr> {
    let mut entries: Vec<RefEntry> = Vec::new();
    for ir in b.modules.iter() {
        collect_entries(&ir.module, &mut entries)?;
    }
    let mut layout_pairs: Vec<(u32, u32)> = Vec::new();
    for (set, bgl) in p._bgls.iter().enumerate() {
        for e in bgl._entries.iter() {
            layout_pairs.push((set as u32, e.binding));
        }
    }
    for e in entries.iter() {
        if !layout_pairs
            .iter()
            .any(|(s, bnd)| *s == e.group && *bnd == e.binding)
        {
            log::error!(
                "shader {:?} 多绑定 set={} binding={}",
                ShaderErr::LayoutMismatch,
                e.group,
                e.binding
            );
            return Err(ShaderErr::LayoutMismatch);
        }
    }
    for (s, bnd) in layout_pairs.iter() {
        if !entries.iter().any(|e| e.group == *s && e.binding == *bnd) {
            log::error!(
                "shader {:?} 缺绑定 set={s} binding={bnd}",
                ShaderErr::LayoutMismatch
            );
            return Err(ShaderErr::LayoutMismatch);
        }
    }
    m._refl = ReflectionTable { entries };
    Ok(())
}

// 设计预期（伪码·示意·非唯一实现）：
// 1. entry 给名=按 (stage,name) 命中模块；entry=None=收集该 stage 全部入口，名唯一则采纳、缺失或歧义=Err(NoEntry)。
// 2. binding_map=(set,binding)→GLSL 绑定位（按布局槽表定位；缺槽=Err(SlotMissing)）。
// 3. glsl-out 出码 ES 3.0 文本（std140）；任一失败=Err(Emit)。
/// 入口定位：给名=同 (stage,name) 命中的首个模块；None=该 stage 入口名收集，唯一才采纳（缺失/歧义=None→上层 Err）。
fn pick_entry<'m>(
    b: &'m CompiledEs300,
    stage: naga::ShaderStage,
    entry_point: Option<&str>,
) -> Option<(&'m ShaderIr, String)> {
    match entry_point {
        Some(name) => b
            .modules
            .iter()
            .find(|ir| {
                ir.module
                    .entry_points
                    .iter()
                    .any(|ep| ep.stage == stage && ep.name == name)
            })
            .map(|ir| (ir, name.to_string())),
        None => {
            let mut found: Option<(&'m ShaderIr, String)> = None;
            for ir in b.modules.iter() {
                for ep in ir.module.entry_points.iter() {
                    if ep.stage != stage {
                        continue;
                    }
                    match &found {
                        Some((_, n)) if *n == ep.name => {}
                        Some(_) => return None,
                        None => found = Some((ir, ep.name.clone())),
                    }
                }
            }
            found
        }
    }
}

/// 解析表达式句柄背后的全局变量（含 Access/Load 链）。
fn resolve_gv(
    f: &naga::Function,
    e: naga::Handle<naga::Expression>,
) -> Option<naga::Handle<naga::GlobalVariable>> {
    let mut cur = e;
    for _ in 0..8 {
        match f.expressions[cur] {
            naga::Expression::GlobalVariable(h) => return Some(h),
            naga::Expression::Access { base, .. } | naga::Expression::AccessIndex { base, .. } => cur = base,
            naga::Expression::Load { pointer } => cur = pointer,
            _ => return None,
        }
    }
    None
}

/// 从产物收集反射条目（与 register_impl 同收集面，不做布局对表）。 @internal
pub(crate) fn reflection_of_impl(b: &CompiledEs300) -> Result<ReflectionTable, ShaderErr> {
    let mut entries: Vec<RefEntry> = Vec::new();
    for ir in b.modules.iter() {
        collect_entries(&ir.module, &mut entries)?;
    }
    Ok(ReflectionTable { entries })
}

/// 取全局变量的 (group,binding) 键。
fn bind_key(m: &naga::Module, h: naga::Handle<naga::GlobalVariable>) -> Option<(u32, u32)> {
    m.global_variables[h].binding.map(|rb| (rb.group, rb.binding))
}

/// 设计预期：GLSL（ES3.0 无分离纹理/采样器）把每个 `texture_2d`+`sampler` 合成一个
/// `sampler2D`，其单元号取**纹理**条目的槽（与 naga GLSL 后端同源）；故采样器对象必须绑到
/// 配对纹理的单元，否则该单元无采样器对象→用纹理默认状态（NEAREST_MIPMAP_LINEAR）→单级纹理
/// 不完整→采样恒黑。本函数从 IR 的 `ImageSample` 收集 (纹理键 → 采样器键) 配对表。
pub(crate) fn sampler_pairs_impl(b: &CompiledEs300) -> Vec<((u32, u32), (u32, u32))> {
    let mut out: Vec<((u32, u32), (u32, u32))> = Vec::new();
    for ir in b.modules.iter() {
        for (_fh, f) in ir.module.functions.iter() {
            for (_eh, e) in f.expressions.iter() {
                if let naga::Expression::ImageSample { image, sampler, .. } = e {
                    let tk = resolve_gv(f, *image).and_then(|h| bind_key(&ir.module, h));
                    let sk = resolve_gv(f, *sampler).and_then(|h| bind_key(&ir.module, h));
                    if let (Some(t), Some(s)) = (tk, sk) {
                        let pair = (t, s);
                        if !out.contains(&pair) {
                            out.push(pair);
                        }
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn emit_stage_impl(
    b: &CompiledEs300,
    stage: naga::ShaderStage,
    entry_point: Option<&str>,
    slots: &SlotTable,
) -> Result<EmittedStage, ShaderErr> {
    let (ir, name) = pick_entry(b, stage, entry_point).ok_or_else(|| {
        log::error!(
            "shader {:?} stage={stage:?} entry_point={entry_point:?}",
            ShaderErr::NoEntry
        );
        ShaderErr::NoEntry
    })?;
    let mut bmap = naga::back::glsl::BindingMap::new();
    for (_h, gv) in ir.module.global_variables.iter() {
        if let Some(rb) = gv.binding {
            let key = pack(rb.group, rb.binding);
            // 三族分表：取样器按类型判（Handle 域纹理/取样器同域，靠 TypeInner 区分）。
            let is_sampler = matches!(ir.module.types[gv.ty].inner, naga::TypeInner::Sampler { .. });
            let seg = match gv.space {
                AddressSpace::Uniform => &slots.ubo,
                _ if is_sampler => &slots.smp,
                _ => &slots.tex,
            };
            let slot = seg.iter().position(|x| *x == Some(key)).ok_or_else(|| {
                log::error!(
                    "shader {:?} set={} binding={}",
                    ShaderErr::SlotMissing,
                    rb.group,
                    rb.binding
                );
                ShaderErr::SlotMissing
            })?;
            bmap.insert(rb, slot as u8);
        }
    }
    let options = naga::back::glsl::Options {
        version: naga::back::glsl::Version::new_gles(300),
        // 坐标系对齐 wgpu（GL 后端同款）：顶点末尾追加 gl_Position.y 取反 + z 从 [0,1] 映到 [-1,1]。
        // 代价/配套：正面绕序随之镜像（见 state 的 front face 映射）；copy 路径不再做行翻。
        writer_flags: naga::back::glsl::WriterFlags::ADJUST_COORDINATE_SPACE,
        binding_map: bmap,
        zero_initialize_workgroup_memory: false,
    };
    let popts = naga::back::glsl::PipelineOptions {
        shader_stage: stage,
        entry_point: name.clone(),
        multiview: None,
    };
    let policies = naga::proc::BoundsCheckPolicies::default();
    let mut out = String::new();
    let reflection = {
        let mut writer =
            naga::back::glsl::Writer::new(&mut out, &ir.module, &ir.info, &options, &popts, policies)
                .map_err(|e| {
                log::error!("shader {:?} init: {e:?}", ShaderErr::Emit);
                ShaderErr::Emit
            })?;
        writer.write().map_err(|e| {
            log::error!("shader {:?}: {e:?}", ShaderErr::Emit);
            ShaderErr::Emit
        })?
    };
    // naga 回传的 uniforms 表键=GlobalVariable，值=该段实际生成的 GLSL 名
    //（uniform block 即块名）。只收 Uniform 域，纹理/采样器另有配对表。
    let blocks = reflection
        .uniforms
        .into_iter()
        .filter_map(|(handle, name)| {
            let gv = &ir.module.global_variables[handle];
            match (gv.space, gv.binding) {
                (AddressSpace::Uniform, Some(rb)) => Some((name, (rb.group, rb.binding))),
                _ => None,
            }
        })
        .collect();
    Ok(EmittedStage { code: out, blocks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader::{compile_to_es300, emit_stage, reflection_register};
    use crate::types::ShaderSource as SS;

    const WGSL: &str = "@group(0) @binding(0) var<uniform> u: vec4<f32>;\n@vertex\nfn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> { return u; }";

    /// WGSL 转译：产物 IR + 反射条目 + 按入口出 ES300。
    #[test]
    fn wgsl_compile_and_emit_test() {
        let src = SS::Wgsl(WGSL.into());
        let blob = compile_to_es300(&src, Some("t")).expect("转译应成功");
        assert_eq!(blob.modules.len(), 1, "WGSL 单模块");
        let mut entries = Vec::new();
        collect_entries(&blob.modules[0].module, &mut entries).expect("收条目");
        assert_eq!(entries.len(), 1);
        assert_eq!((entries[0].group, entries[0].binding), (0, 0));
        assert_eq!(entries[0].kind, BindingKind::UniformBuffer);
        let mut slots = SlotTable::default();
        slots.ubo[0] = Some(pack(0, 0));
        let glsl = emit_stage(&blob, naga::ShaderStage::Vertex, Some("vs"), &slots).expect("出码");
        assert!(glsl.contains("#version 300 es"), "ES300 头: {glsl}");
    }

    /// 语法错=错误码上递（不 panic）。
    #[test]
    fn wgsl_syntax_error_returns_err_test() {
        let src = SS::Wgsl("@vertex fn vs( { }".into());
        assert_eq!(
            compile_to_es300(&src, Some("bad")).err(),
            Some(ShaderErr::ParseWgsl)
        );
    }

    /// GLSL 按阶段单源（desc-align-wgpu25 形制）：源自带 #version 头、naga 自解析版本。
    #[test]
    fn glsl_stage_source_compile_test() {
        use crate::types::ShaderStage;
        let src = SS::Glsl {
            shader: "#version 450\nvoid main() { gl_Position = vec4(0.0); }".into(),
            stage: ShaderStage::Vertex,
            defines: &[],
        };
        let blob = compile_to_es300(&src, Some("g")).expect("GLSL 单源应编译通过");
        assert_eq!(blob.modules.len(), 1, "单段=单 IR 模块");
    }
    /// GLSL 语法错=前端解析错，错误码上递（不 panic）。缺 #version 头不设防（naga 有默认版本回退，实测不 Err）。
    #[test]
    fn glsl_syntax_error_returns_err_test() {
        use crate::types::ShaderStage;
        let src = SS::Glsl {
            shader: "void main( {".into(),
            stage: ShaderStage::Fragment,
            defines: &[],
        };
        assert!(compile_to_es300(&src, Some("g2")).is_err(), "语法错应 Err");
    }

    /// entry_point=None：该 stage 唯一入口自动选（实现批 desc-align-wgpu25）。
    #[test]
    fn emit_none_entry_autopick_test() {
        let src = SS::Wgsl(WGSL.into());
        let blob = compile_to_es300(&src, Some("t")).expect("转译");
        let mut slots = SlotTable::default();
        slots.ubo[0] = Some(pack(0, 0));
        let glsl =
            emit_stage(&blob, naga::ShaderStage::Vertex, None, &slots).expect("唯一入口应自动选");
        assert!(glsl.contains("#version 300 es"), "ES300 头: {glsl}");
    }
    /// entry_point=None 且该 stage 无入口=Err(NoEntry)。
    #[test]
    fn emit_none_entry_missing_err_test() {
        let src = SS::Wgsl(WGSL.into());
        let blob = compile_to_es300(&src, Some("t")).expect("转译");
        let slots = SlotTable::default();
        assert_eq!(
            emit_stage(&blob, naga::ShaderStage::Fragment, None, &slots).err(),
            Some(ShaderErr::NoEntry),
            "该 stage 无入口=NoEntry"
        );
    }
    /// GLSL defines 注入 naga 预处理：宏参与解析；无 define=未知符号 Err。
    #[test]
    fn glsl_defines_apply_test() {
        use crate::types::ShaderStage;
        let mk = |defines: &'static [(&'static str, &'static str)]| SS::Glsl {
            shader: "#version 450\nvoid main() { gl_Position = vec4(MAGIC_X); }".into(),
            stage: ShaderStage::Vertex,
            defines,
        };
        compile_to_es300(&mk(&[("MAGIC_X", "1.0")]), Some("gd")).expect("defines 注入后应可解析");
        assert!(
            compile_to_es300(&mk(&[]), Some("gd2")).is_err(),
            "无 define=未知符号应 Err"
        );
    }

    /// 反射对表：命中 Ok；源缺/多绑定=Err(LayoutMismatch)。
    #[test]
    fn register_cross_check_test() {
        use crate::entry::{BindGroupLayout, PipelineLayout, ShaderModule};
        use crate::shader::ReflectionTable;
        use crate::types::{BindGroupLayoutEntry, BindingType, BufferBindingType, ShaderStages};
        let src = SS::Wgsl(WGSL.into());
        let blob = compile_to_es300(&src, Some("t")).expect("转译");
        let mk = |binding: u32| PipelineLayout {
            _bgls: vec![BindGroupLayout {
                _entries: vec![BindGroupLayoutEntry {
                    binding,
                    visibility: ShaderStages::VERTEX,
                    count: None,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                }],
            }],
        };
        let mut m = ShaderModule {
            _refl: ReflectionTable::default(),
            _compiled: compile_to_es300(&src, Some("t")).expect("转译"),
        };
        reflection_register(&mut m, &mk(0), &blob).expect("对表应通过");
        assert_eq!(m._refl.entries.len(), 1, "对表通过后登记");
        let mut m2 = ShaderModule {
            _refl: ReflectionTable::default(),
            _compiled: compile_to_es300(&src, Some("t")).expect("转译"),
        };
        assert_eq!(
            reflection_register(&mut m2, &mk(1), &blob).err(),
            Some(ShaderErr::LayoutMismatch),
            "缺/多绑定=Err"
        );
    }

    /// 采样入口候选集：只取纹理类、重复去重、空反射=空表。
    #[test]
    fn sampler_targets_texture_only_test() {
        use crate::shader::{BindingKind, RefEntry, ReflectionTable};
        let mk = |g: u32, b: u32, k: BindingKind| RefEntry {
            group: g,
            binding: b,
            kind: k,
            name: String::new(),
        };
        let refl = ReflectionTable {
            entries: vec![
                mk(0, 1, BindingKind::Sampler),
                mk(1, 0, BindingKind::UniformBuffer),
                mk(0, 2, BindingKind::Texture),
                mk(0, 2, BindingKind::Texture),
            ],
        };
        assert_eq!(
            sampler_targets_impl(&refl),
            vec![(0, 2)],
            "只取纹理类且去重（采样器条目本身不出码）"
        );
        assert!(
            sampler_targets_impl(&ReflectionTable::default()).is_empty(),
            "空反射=空表"
        );
    }
}
// 设计预期（伪码·示意·非唯一实现）：设计：sampler-unit-assign 切片 1。
// 取 refl.entries 里 kind==BindingKind::Texture 的 (group,binding) → 去重 → 升序。
// 依据：naga GLSL 后端对 Sampler 全局直接 continue 不出码（back/glsl/mod.rs:964），
// 合并后的 sampler2D 即纹理全局，名字取纹理侧 (group,binding)。
/// 采样入口候选集（契约见 `shader::sampler_targets` 壳注释）。 @internal
pub(crate) fn sampler_targets_impl(refl: &ReflectionTable) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = refl
        .entries
        .iter()
        .filter(|e: &&RefEntry| e.kind == BindingKind::Texture)
        .map(|e: &RefEntry| (e.group, e.binding))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}
