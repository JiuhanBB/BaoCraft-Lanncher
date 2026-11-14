#!/usr/bin/env bash
# 本地验证脚本（替代 CI）。
#
#   ./scripts/verify.sh          # 只跑不依赖外网的检查
#   ./scripts/verify.sh --net    # 额外跑需要联网的例子（下载 / Mojang API）
#
# 任何一步失败都会立刻退出并保留现场。
set -uo pipefail

NET=0
[[ "${1:-}" == "--net" ]] && NET=1

cd "$(dirname "$0")/.."
fail=0
pass=0

step() {
    local name="$1"
    shift
    printf '\n\033[1m== %s ==\033[0m\n' "$name"
    if "$@"; then
        pass=$((pass + 1))
    else
        fail=$((fail + 1))
        printf '\033[31m失败：%s\033[0m\n' "$name"
    fi
}

# ---- 基础门禁 ----
step "cargo fmt --check" cargo fmt --all -- --check
step "cargo clippy -D warnings" cargo clippy --all-targets -- -D warnings
step "cargo test --workspace" cargo test --workspace
step "cargo build --release" cargo build --release
step "cargo build --release --examples" cargo build --release --examples

# ---- 不需要外网的端到端例子 ----
for ex in jar_field natives_exclude script_probe launch_matrix java8_chain \
          modpack_rollback java_bounds_check export_roundtrip \
          modpack_settings_keep instance_ops; do
    step "example: $ex" "./target/release/examples/$ex"
done

# ---- 需要外网的例子 ----
if [[ $NET -eq 1 ]]; then
    for ex in smoke resource_install java_detect java_pick natives_probe \
              classpath_dupes asset_mode_check loader_extra modpack_optifine \
              bcl_pack_chain chain_plan mod_updates; do
        step "example(net): $ex" "./target/release/examples/$ex"
    done
else
    echo
    echo "（跳过联网例子；加 --net 可一起跑）"
fi

echo
printf '通过 %d 项，失败 %d 项\n' "$pass" "$fail"
[[ $fail -eq 0 ]] || exit 1
