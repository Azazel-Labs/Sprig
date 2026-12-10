//! Translates the math of Sprig's WGSL shaders to HLSL with naga, for engines that compile HLSL or Slang.
//!
//! Each shader is two WGSL files: its math (paint.wgsl, fx.wgsl), which reads records only through `sprig_*`
//! accessors, and a wgpu prelude (paint_wgpu.wgsl, fx_wgpu.wgsl) that defines those accessors from its bindings
//! and holds the entry points. naga translates the two together, as wgpu does; [`core_hlsl`] then keeps the math
//! alone: what the prelude defines (its functions and resources, and the entry points' input and output structs)
//! is dropped, and the accessors are declared before the first function, for the engine's own bindings to define.
//! The result is the math the wgpu renderer runs, so the HLSL can't drift from the WGSL.

/// naga's HLSL for the WGSL module `wgsl`, whole.
fn hlsl(wgsl: &str) -> Result<String, String> {
    let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .map_err(|e| format!("{e:?}"))?;
    let options = naga::back::hlsl::Options {
        shader_model: naga::back::hlsl::ShaderModel::V5_1,
        ..Default::default()
    };
    let pipeline = naga::back::hlsl::PipelineOptions::default();
    let mut out = String::new();
    naga::back::hlsl::Writer::new(&mut out, &options, &pipeline)
        .write(&module, &info, None)
        .map_err(|e| format!("{e:?}"))?;
    Ok(out)
}

/// The names of the functions WGSL source `wgsl` defines, in order.
fn wgsl_functions(wgsl: &str) -> Vec<&str> {
    wgsl.lines()
        .filter_map(|l| l.strip_prefix("fn "))
        .filter_map(|l| l.split('(').next())
        .map(str::trim)
        .collect()
}

/// The names of the entry points WGSL source `wgsl` defines.
fn entry_points(wgsl: &str) -> Vec<&str> {
    let lines: Vec<&str> = wgsl.lines().collect();
    lines
        .windows(2)
        .filter(|w| matches!(w[0].trim(), "@vertex" | "@fragment" | "@compute"))
        .filter_map(|w| w[1].strip_prefix("fn ")?.split('(').next())
        .collect()
}

/// The name a top-level HLSL item declares: a function's or a struct's.
fn item_name(first: &str) -> Option<&str> {
    if let Some(rest) = first.strip_prefix("struct ") {
        return rest.split([' ', '{']).next();
    }
    let open = first.find('(')?;
    first[..open].rsplit(' ').next()
}

/// HLSL prototype for the function whose first line is `first`, its parameters named without naga's suffixes.
fn prototype(first: &str) -> String {
    let first = first.trim_end_matches(" {").trim_end();
    let (head, params) = first.split_once('(').unwrap_or((first, ")"));
    let params = params.trim_end_matches(')');
    let params: Vec<String> = params
        .split(", ")
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (ty, name) = p.rsplit_once(' ').unwrap_or(("", p));
            let name = name.trim_end_matches(|c: char| c.is_ascii_digit());
            let name = name.strip_suffix('_').filter(|n| !n.is_empty()).unwrap_or(name);
            format!("{ty} {name}")
        })
        .collect();
    format!("{head}({});", params.join(", "))
}

/// `line` without the doubled parentheses naga puts around an `if`'s condition (`if ((a == b)) {`), which clang
/// based compilers (dxc) warn about, when what's inside them is one expression.
fn single_parens(line: &str) -> String {
    let body = line.trim_start();
    let indent = &line[..line.len() - body.len()];
    let (lead, rest) = match body.strip_prefix("} else ") {
        Some(r) => ("} else ", r),
        None => ("", body),
    };
    if let Some(inner) = rest.strip_prefix("if ((").and_then(|r| r.strip_suffix(")) {")) {
        let mut depth = 0i32;
        let balanced = inner.chars().all(|c| {
            depth += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            depth >= 0
        }) && depth == 0;
        if balanced {
            return format!("{indent}{lead}if ({inner}) {{");
        }
    }
    line.to_owned()
}

/// The math of the shader made of `core` and `prelude` (WGSL), as HLSL: see the module docs. `header` heads it, as
/// lines of a comment, and `guard` names its include guard.
pub fn core_hlsl(core: &str, prelude: &str, header: &str, guard: &str) -> Result<String, String> {
    let whole = hlsl(&format!("{core}{prelude}"))?;
    let defined = wgsl_functions(prelude);
    let entries = entry_points(prelude);
    // The top-level items, as naga writes them: separated by blank lines outside any braces.
    let mut items: Vec<Vec<&str>> = vec![Vec::new()];
    let mut depth = 0i32;
    for line in whole.lines() {
        if line.trim().is_empty() && depth == 0 {
            if items.last().is_some_and(|i| !i.is_empty()) {
                items.push(Vec::new());
            }
            continue;
        }
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        if let Some(item) = items.last_mut() {
            item.push(line);
        }
    }
    let mut kept: Vec<String> = Vec::new();
    let mut prototypes: Vec<(&str, String)> = Vec::new();
    let mut found: Vec<&str> = Vec::new();
    let mut first_function = None;
    for item in items.iter().filter(|i| !i.is_empty()) {
        let first = item[0];
        let name = item_name(first);
        let is_struct = first.starts_with("struct ");
        if is_struct && name.is_some_and(|n| n.starts_with("VertexOutput_") || n.starts_with("FragmentInput_")) {
            continue;
        }
        let is_function = !is_struct && first.contains('(') && !first.trim_end().ends_with(';');
        if is_function {
            if let Some(n) = name.filter(|n| defined.contains(n)) {
                found.push(n);
                if !entries.contains(&n) {
                    prototypes.push((n, prototype(first)));
                }
                continue;
            }
            first_function.get_or_insert(kept.len());
        }
        // Resources are the prelude's: a line at the top level with a register.
        let lines: Vec<String> = item
            .iter()
            .filter(|l| !l.contains(" register("))
            .map(|l| single_parens(l))
            .collect();
        if !lines.is_empty() {
            kept.push(lines.join("\n"));
        }
    }
    if let Some(missing) = defined.iter().find(|d| !found.contains(d)) {
        return Err(format!("naga's HLSL has no function `{missing}`: was it renamed?"));
    }
    if let Some(typedef) = kept
        .iter()
        .flat_map(|k| k.lines())
        .find(|l| l.trim_start().starts_with("typedef "))
    {
        return Err(format!(
            "naga's HLSL has `{typedef}`, which Unreal's dead-code remover drops: use a vector, not an array"
        ));
    }
    prototypes.sort_by_key(|(n, _)| defined.iter().position(|d| d == n));
    let prototypes: Vec<String> = prototypes.into_iter().map(|(_, p)| p).collect();
    let at = first_function.unwrap_or(kept.len());
    let declared = format!(
        "// What the bindings define: each record or texel the math reads, by its index or position.\n{}",
        prototypes.join("\n")
    );
    kept.insert(at, declared);
    let mut out = String::new();
    for line in header.lines() {
        out.push_str(if line.is_empty() { "//" } else { "// " });
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(&format!("\n#ifndef {guard}\n#define {guard}\n\n"));
    out.push_str(&kept.join("\n\n"));
    out.push_str(&format!("\n\n#endif // {guard}\n"));
    Ok(out.replace("// \n", "//\n"))
}

#[cfg(test)]
mod tests {
    use super::core_hlsl;

    #[test]
    fn math_whose_hlsl_has_a_typedef_is_refused() {
        let with_array = "fn pick(x: f32, i: u32) -> f32 { var a = array<f32, 2>(x, 2.0 * x); return a[i]; }
";
        let err = core_hlsl(with_array, "", "Test.", "TEST_H").expect_err("an array constructor is refused");
        assert!(err.contains("typedef"), "{err}");
        let with_vector = "fn pick(x: f32, i: u32) -> f32 { let a = vec2(x, 2.0 * x); return a[i]; }
";
        let hlsl = core_hlsl(with_vector, "", "Test.", "TEST_H").expect("a vector is fine");
        assert!(hlsl.contains("pick(") && !hlsl.contains("typedef"), "{hlsl}");
    }
}
