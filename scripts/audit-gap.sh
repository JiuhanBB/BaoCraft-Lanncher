#!/usr/bin/env bash
# 代码自洽性检查（不跑测试，只做廉价静态核对）。
#   ./scripts/audit-gap.sh
# 文档已精简为仅 README.md，不再依赖 docs/ 下的文件。
set -uo pipefail
cd "$(dirname "$0")/.."
fail=0

check() {
    local name="$1" expected="$2" actual="$3"
    if [[ "$expected" == "$actual" ]]; then
        printf '  ✓ %-32s %s\n' "$name" "$actual"
    else
        printf '  ✗ %-32s 预期 %s，实际 %s\n' "$name" "$expected" "$actual"
        fail=$((fail + 1))
    fi
}

echo "== 代码自洽性检查 =="

# 1) 三个 crate 都在 workspace 里
for crate in bcl-kernel bcl-ui-pc bcl-ui-mobile; do
    if [[ -f "crates/$crate/Cargo.toml" ]]; then
        printf '  ✓ %-32s %s\n' "crate: $crate" "存在"
    else
        printf '  ✗ %-32s 缺失\n' "crate: $crate"
        fail=$((fail + 1))
    fi
done

# 2) 例子数：verify.sh --all 按源码枚举
example_count=$(ls crates/bcl-kernel/examples/*.rs 2>/dev/null | wc -l)
all_count=$(grep -c 'examples/\*\.rs' scripts/verify.sh || true)
if [[ "$all_count" -ge 1 ]]; then
    printf '  ✓ %-32s %s 个（--all 按源码枚举）\n' "例子数" "$example_count"
else
    printf '  ✗ %-32s verify.sh 未按源码枚举例子\n' "例子枚举"
    fail=$((fail + 1))
fi

# 3) 源码里没有裸 TODO/FIXME 或未实现占位。
#    结构化标记 TODO(v2)/TODO(android)/TODO(mobile)/TODO(<platform>) 是允许的
#    空壳说明；先把它们剥掉，再检查剩余内容里是否还有裸 TODO/FIXME 或 panic 宏。
placeholders=$(grep -rnE 'TODO|FIXME|unimplemented!|todo!' crates/ --include=*.rs \
    | sed -E 's/TODO\([a-zA-Z0-9_-]+\)//g' \
    | grep -cE 'TODO|FIXME|unimplemented!|todo!' || true)
check "未实现占位符" "0" "$placeholders"

# 4) Windows 状态：不能出现已被实测否定的「交叉编译通过 / Windows ✅」
if grep -qE '交叉编译通过|Windows ✅' README.md; then
    printf '  ✗ %-32s README 仍有夸大的 Windows 状态\n' "平台表述"
    fail=$((fail + 1))
else
    printf '  ✓ %-32s 与实测一致\n' "平台表述"
fi

# 5) 没有残留的旧 crate 名
old_refs=$(grep -rlE 'bcl_core|bcl-core|bcl_ui::|bcl-ui/' crates/ Cargo.toml 2>/dev/null | wc -l)
check "旧 crate 名残留" "0" "$old_refs"

echo
if [[ $fail -eq 0 ]]; then
    echo "一致性检查全部通过"
else
    echo "一致性检查失败 $fail 项"
    exit 1
fi
