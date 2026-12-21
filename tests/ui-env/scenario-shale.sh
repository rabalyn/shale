# sourced by the fence scenarios that need the real program (start-again-x11.sh, session-end-x11.sh): sets `shale_args` to `--shale FILE`.
# ui-env.sh run --no-display without a program puts a stand-in (its own script) at /usr/local/bin/shale, which a scenario that starts `shale`
# must never get: that run printed the usage of ui-env.sh and waited out its limit (#1182). So the program is looked for here and a missing one is an error.
# Order: --shale FILE, $SHALE, target/release and target/debug of the checkout, then of $CARGO_TARGET_DIR.
scenario_shale() {
    local f=${1:-} c d
    shale_args=()
    if [ "$f" = --shale ]; then f=${2:?--shale needs a file}; else f=${SHALE:-}; fi
    if [ -z "$f" ]; then
        for d in "$root/target" "${CARGO_TARGET_DIR:-}"; do
            [ -n "$d" ] || continue
            for c in "$d/release/shale" "$d/debug/shale"; do
                if [ -x "$c" ]; then f=$c; break 2; fi
            done
        done
    fi
    if [ -z "$f" ] || [ ! -x "$f" ]; then echo "no shale binary for the scenario (cargo build, or --shale FILE, or SHALE=FILE)" >&2; exit 1; fi
    shale_args=(--shale "$f")
}
