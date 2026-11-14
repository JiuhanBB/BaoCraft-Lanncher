#!/usr/bin/env bash
# 文档 ↔ 代码一致性检查（不跑测试，只做廉价静态核对）。
#   ./scripts/audit-gap.sh
# 任何一项不符就退出 1，避免 docs/PCL-GAP.md 里的数字/状态悄悄过期。
set -uo pipefail
cd "$(dirname "$0")/.."
fail=0

check() {
    local name="$1" expected="$2" actual="$3"
    if [[ "$expected" == "$actual" ]]; then
        printf '  ✓ %-32s %s\n' "$name" "$actual"
    else
        printf '  ✗ %-32s 文档/预期 %s，实际 %s\n' "$name" "$expected" "$actual"
        fail=$((fail + 1))
    fi
}

echo "== 文档 ↔ 代码一致性 =="

# 1) CrashKind 变体数：文档 H3 里写死了这个数字
doc_kinds=$(grep -oE '崩溃分析 [0-9]+ 类规则' docs/PCL-GAP.md | head -1 | grep -oE '[0-9]+')
real_kinds=$(awk '/pub enum CrashKind \{/,/^\}/' crates/bcl-core/src/crash.rs | grep -cE '^\s+[A-Z][A-Za-z]+,')
check "CrashKind 变体数" "$doc_kinds" "$real_kinds"

# 2) 例子数：README 与 verify.sh --all 都按源码枚举
example_count=$(ls crates/bcl-core/examples/*.rs 2>/dev/null | wc -l)
all_count=$(grep -c 'examples/\*\.rs' scripts/verify.sh || true)
if [[ "$all_count" -ge 1 ]]; then
    printf '  ✓ %-32s %s 个（--all 按源码枚举）\n' "例子数" "$example_count"
else
    printf '  ✗ %-32s verify.sh 未按源码枚举例子\n' "例子枚举"
    fail=$((fail + 1))
fi

# 3) 文档里不该再有「EasyTier 编排仍为计划项」这类过期表述
if grep -q 'EasyTier 二进制编排仍为计划项' docs/PCL-GAP.md; then
    printf '  ✗ %-32s F3 仍写着编排是计划项\n' "F3 状态"
    fail=$((fail + 1))
else
    printf '  ✓ %-32s 已更新为「编排已完成」\n' "F3 状态"
fi

# 4) 源码里没有未实现占位（TODO/unimplemented!/todo!）
placeholders=$(grep -rnE 'TODO|FIXME|unimplemented!|todo!' crates/ --include=*.rs | wc -l)
check "未实现占位符" "0" "$placeholders"

# 5) Windows 状态：不能出现已被实测否定的「交叉编译通过 / Windows ✅」
if grep -qE '交叉编译通过|Windows ✅' README.md docs/*.md; then
    printf '  ✗ %-32s 仍有夸大的 Windows 状态\n' "平台表述"
    fail=$((fail + 1))
else
    printf '  ✓ %-32s 与实测一致\n' "平台表述"
fi

echo
if [[ $fail -eq 0 ]]; then
    echo "一致性检查全部通过"
else
    echo "一致性检查失败 $fail 项"
    exit 1
fi
