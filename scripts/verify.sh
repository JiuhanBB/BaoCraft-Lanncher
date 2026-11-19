#!/usr/bin/env bash
# 本地验证脚本（替代 CI）。
#
#   ./scripts/verify.sh          # 文档一致性 + 只跑不依赖外网的检查
#   ./scripts/verify.sh --net    # 额外跑需要联网的例子（下载 / Mojang API）
#   ./scripts/verify.sh --all    # 再把 target/release/examples 下每个例子都跑一遍
#
# 任何一步失败都会立刻退出并保留现场。
set -uo pipefail

NET=0
ALL=0
case "${1:-}" in
    --net) NET=1 ;;
    --all) NET=1; ALL=1 ;;
esac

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

# 联网例子专用：Mojang / BMCLAPI 偶发 TLS 中断会让一次长跑白费，
# 所以失败后重试一次。只对"看起来是网络错误"的输出重试，
# 逻辑断言失败（assert / ensure）不会重试，避免掩盖真 bug。
step_net() {
    local name="$1"
    shift
    printf '\n\033[1m== %s ==\033[0m\n' "$name"
    local log
    log=$(mktemp)
    if "$@" >"$log" 2>&1; then
        cat "$log"
        pass=$((pass + 1))
        rm -f "$log"
        return
    fi
    # 只在输出像网络错误时重试（确定性断言失败绝不重试）。
    # 模式要覆盖 HTTP 429 限流 —— 之前漏了它，导致限流期间
    # launch_fabric / launch_forge 根本没被重试就判失败。
    # 最多 3 次，退避 15s/30s/45s：限流需要比瞬时 TLS 中断更久恢复。
    local is_net='请求失败|timed out|TLS|Connection|GnuTLS|网络|error sending request|dns error|退出码 1：|安装失败|429|Too Many Requests|handshake eof'
    local attempt=1
    while [[ $attempt -le 3 ]] && grep -qE "$is_net" "$log"; do
        printf '\033[33m网络抖动，第 %s 次重试：%s\033[0m\n' "$attempt" "$name"
        sleep $((attempt * 15))
        if "$@" >"$log" 2>&1; then
            cat "$log"
            pass=$((pass + 1))
            printf '（重试后通过）\n'
            rm -f "$log"
            return
        fi
        attempt=$((attempt + 1))
    done
    cat "$log"
    fail=$((fail + 1))
    printf '\033[31m失败：%s\033[0m\n' "$name"
    rm -f "$log"
}

# ---- 基础门禁 ----
step "文档 ↔ 代码一致性" ./scripts/audit-gap.sh
step "cargo fmt --check" cargo fmt --all -- --check
step "cargo clippy -D warnings" cargo clippy --all-targets -- -D warnings
step "cargo test --workspace" cargo test --workspace
step "cargo build --release" cargo build --release
step "cargo build --release --examples" cargo build --release --examples

# ---- 不需要外网的端到端例子 ----
if [[ $ALL -eq 0 ]]; then
    for ex in jar_field natives_exclude script_probe launch_matrix java8_chain \
              modpack_rollback java_bounds_check export_roundtrip \
              modpack_settings_keep instance_ops; do
        step "example: $ex" "./target/release/examples/$ex"
    done
fi

# ---- 需要外网的例子 ----
if [[ $ALL -eq 1 ]]; then
    : # --all 会在下面全量跑，不重复
elif [[ $NET -eq 1 ]]; then
    for ex in smoke resource_install java_detect java_pick natives_probe \
              classpath_dupes asset_mode_check loader_extra modpack_optifine \
              bcl_pack_chain mod_updates optifine_installer optifine_modern skin_server; do
        step_net "example(net): $ex" "./target/release/examples/$ex"
    done
else
    echo
    echo "（跳过联网例子；加 --net 可一起跑）"
fi

# ---- --all：把每个例子都跑一遍，防止「验证手段自己腐烂」 ----
#
# 上一轮发现 instance_ops / modpack / launch_test 因为依赖早已消失的
# /tmp 夹具而直接失败，却没人注意到。这里自动发现并逐个执行。
if [[ $ALL -eq 1 ]]; then
    echo
    printf '\033[1m== 全量例子（--all）==\033[0m\n'
    # 按源码枚举（而不是扫二进制目录）：这样删掉的例子不会残留、
    # cargo 生成的哈希副本也不会被当成两个例子跑。
    for src in crates/bcl-kernel/examples/*.rs crates/bcl-ui-pc/examples/*.rs crates/bcl-ui-mobile/examples/*.rs; do
        [[ -f "$src" ]] || continue
        name=$(basename "$src" .rs)
        exe="target/release/examples/$name"
        if [[ ! -x "$exe" ]]; then
            printf '\033[31m失败：例子 %s 有源码但没有构建产物 %s\033[0m\n' "$name" "$exe"
            fail=$((fail + 1))
            continue
        fi
        step_net "example(all): $name" "$exe"
    done
fi

echo
printf '通过 %d 项，失败 %d 项\n' "$pass" "$fail"
[[ $fail -eq 0 ]] || exit 1
