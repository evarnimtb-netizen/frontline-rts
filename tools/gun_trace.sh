#!/usr/bin/env bash
# Traces AI-vs-AI matches and prints the gun funnel (tools/gun_funnel.py):
# why guns do or do not put armour out of action. About 1.5 minutes for the
# default 40 matches.
#
#   tools/gun_trace.sh OUTDIR [SEEDS] [FIRST_SEED] [-o OVERRIDE.toml]...
#
# Plays seeds FIRST_SEED .. FIRST_SEED+SEEDS-1 (default 20 from 1) with both
# base orders, five matches at a time, one trace file per match in OUTDIR.
set -u
cd "$(dirname "$0")/.."
OUT=${1:?usage: tools/gun_trace.sh OUTDIR [SEEDS] [FIRST_SEED] [-o OVERRIDE]...}
N=${2:-20}
FIRST=${3:-1}
shift $(($# < 3 ? $# : 3))
OVS=()
while [ $# -gt 0 ]; do
    [ "$1" = "-o" ] && shift
    OVS+=(--rules-override "${1:?-o needs a file}")
    shift
done
mkdir -p "$OUT"
rm -f "$OUT"/*.jsonl
# Workers get OUT and the override flags through the environment (one flag
# per line), so paths with spaces or quotes survive.
export GT_OUT=$OUT
GT_OVS=$(printf '%s\n' ${OVS[@]+"${OVS[@]}"})
export GT_OVS
for s in $(seq "$FIRST" $((FIRST + N - 1))); do
    echo "$s n"
    echo "$s s"
done | xargs -P 5 -L 1 bash -c '
    seed=$1 side=$2
    ov=(); [ -z "$GT_OVS" ] || mapfile -t ov <<<"$GT_OVS"
    swap=(); [ "$side" = s ] && swap=(--swap-bases)
    exec target/release/frontline-cli skirmish --ai-vs-ai --seed "$seed" --minutes 45 --threads 1 \
        ${swap[@]+"${swap[@]}"} ${ov[@]+"${ov[@]}"} --gun-trace "$GT_OUT/m$seed$side.jsonl" >/dev/null 2>&1' bash
python3 -I tools/gun_funnel.py "$OUT"/*.jsonl
