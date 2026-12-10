#!/bin/bash
# Compiles sprig-capi's HLSL shaders (the math sprig-capi-gen writes, with the reference bindings) as each
# compiler here takes them, warnings as errors: dxc as HLSL 2021 and 2018 to DXIL, and, where it can, to SPIR-V
# for Vulkan; and slangc, when it's installed. DXC names the dxc to use (CI: the Windows SDK's).
set -u
cd "$(dirname "$0")/../crates/sprig-capi/shaders" || exit 1
dxc=${DXC:-dxc}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
run() {
    if ! "$@" >"$work/log" 2>&1 || [ -s "$work/log" ]; then
        echo "FAILED: $*"
        head -30 "$work/log"
        failed=1
    fi
}
echo 'float4 main() : SV_Target0 { return 0; }' >"$work/probe.hlsl"
spirv=0
"$dxc" -nologo -spirv -T ps_6_0 -E main "$work/probe.hlsl" -Fo "$work/probe.spv" >/dev/null 2>&1 && spirv=1
for shader in paint fx; do
    printf '#include "sprig_%s.hlsl"\n#include "sprig_%s_bindings.hlsl"\n' "$shader" "$shader" >"$work/$shader.hlsl"
    for stage in "vs vs_6_0 vertex" "fs ps_6_0 fragment"; do
        set -- $stage
        for version in 2021 2018; do
            run "$dxc" -nologo -WX -HV "$version" -I . -T "$2" -E "$1" "$work/$shader.hlsl" -Fo "$work/out.dxil"
        done
        if [ "$spirv" = 1 ]; then
            run "$dxc" -nologo -WX -spirv -DSPRIG_CLIP_Y_DOWN -I . -T "$2" -E "$1" "$work/$shader.hlsl" -Fo "$work/out.spv"
        fi
        if command -v slangc >/dev/null; then
            run slangc "$work/$shader.hlsl" -I . -DSPRIG_CLIP_Y_DOWN -target spirv -entry "$1" -stage "$3" -o "$work/slang.spv"
        fi
    done
done
echo "dxc: DXIL$([ "$spirv" = 1 ] && echo ' and SPIR-V'); slangc: $(command -v slangc >/dev/null && echo yes || echo 'not installed')"
[ "$failed" = 0 ] && echo "HLSL-OK"
exit "$failed"
