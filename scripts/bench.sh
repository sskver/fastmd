#!/usr/bin/env bash
# Run a command on quiet cores: pins it to BENCH_CPUS (default 2-5), moves every
# other process of this user off those cores and their SMT siblings for the
# duration, pauses baloo's indexer, and restores everything on exit (also on
# Ctrl-C). Needs no root: it can only move your own processes.
#   scripts/bench.sh cargo bench --bench convert
#   BENCH_CPUS=2-9 scripts/bench.sh review/patho.sh
set -euo pipefail

cpus=${BENCH_CPUS:-2-5}

# expand "2-5,8" into one cpu per line
expand() { tr ',' '\n' <<<"$1" | awk -F- 'NF==2{for(i=$1;i<=$2;i++)print i; next}{print}'; }

bench=$(expand "$cpus" | sort -un)
# every cpu that shares a physical core with a bench cpu is off limits too
reserved=$(for c in $bench; do
  expand "$(cat /sys/devices/system/cpu/cpu"$c"/topology/thread_siblings_list)"
done | sort -un)
online=$(expand "$(cat /sys/devices/system/cpu/online)" | sort -un)
rest=$(awk 'NR==FNR{r[$1]=1; next} !($1 in r){print $1}' <(echo "$reserved") <(echo "$online") | paste -sd,)
[ -n "$rest" ] || { echo "bench.sh: no cpu left for everything else" >&2; exit 1; }

saved=$(mktemp)
baloo_paused=0

restore() {
  trap - EXIT INT TERM
  if [ -s "$saved" ]; then
    while read -r tid mask; do
      taskset -p "$mask" "$tid" >/dev/null 2>&1 || true
    done <"$saved"
  fi
  [ "$baloo_paused" = 1 ] && balooctl6 resume >/dev/null 2>&1 || true
  rm -f "$saved"
  echo "bench.sh: affinity restored" >&2
}
trap restore EXIT INT TERM

uid=$(id -u)
moved=0
for t in /proc/[0-9]*/task/[0-9]*; do
  [ -O "$t" ] || continue
  tid=${t##*/}
  mask=$(taskset -p "$tid" 2>/dev/null | awk '{print $NF}') || continue
  [ -n "$mask" ] || continue
  # only threads that may currently run on a reserved cpu need moving
  list=$(taskset -cp "$tid" 2>/dev/null | sed 's/.*: //') || continue
  hit=0
  for c in $(expand "$list"); do
    if grep -qx "$c" <<<"$reserved"; then hit=1; break; fi
  done
  [ "$hit" = 1 ] || continue
  echo "$tid $mask" >>"$saved"
  taskset -pc "$rest" "$tid" >/dev/null 2>&1 && moved=$((moved + 1)) || true
done

if command -v balooctl6 >/dev/null && balooctl6 status 2>/dev/null | grep -q "state: Running\|state: Idle"; then
  balooctl6 suspend >/dev/null 2>&1 && baloo_paused=1
fi

echo "bench.sh: $moved threads moved off cpus $(echo $reserved | tr ' ' ,) to $rest; running on $cpus" >&2
taskset -c "$cpus" "$@"
