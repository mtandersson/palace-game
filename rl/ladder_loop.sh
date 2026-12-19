#!/usr/bin/env bash
# Keep training from the current champion until two runs in a row fail the
# gate. Each round: PPO from rl/runs/champion.pt (self-play, past pool plus
# the last three champions), then rl/gate.py on its final checkpoint.
# Usage (inside `nix develop .#rl-rocm`): rl/ladder_loop.sh FIRST_RUN_NUMBER
set -uo pipefail
cd "$(dirname "$0")/.."
n=${1:?first run number, e.g. 9}
fails=0
critic=${CRITIC:-rl/runs/ppo-8/critic.pt}
four=${FOUR:-0}       # share of deals with 4 cards per row (training and gate)
warmup=${WARMUP:-2}   # critic-only updates at the start of each run
while [ "$fails" -lt 2 ]; do
  name=ppo-$n
  mapfile -t champs < <(ls rl/runs/ladder-*.pt | sort | tail -3)
  echo "=== $name from champion ($(date '+%F %T')), pool: ${champs[*]}"
  python rl/train_ppo.py --init rl/runs/champion.pt --critic-init "$critic" --critic-warmup "$warmup" --four-frac "$four" \
    --self-envs 1536 --past-envs 512 --medium-envs 96 --easy-envs 32 --lr 1e-4 --entropy 0.003 \
    --updates 400 --table-cutoff --stall-penalty 1.0 --seed "$n" --pool-from "${champs[@]}" \
    --name "$name" || { echo "training failed"; exit 1; }
  cp "rl/runs/$name/epoch400.pt" "rl/runs/$name-final.pt"
  gate=$(python rl/gate.py --four-frac "$four" "rl/runs/$name-final.pt" 2>&1 | grep -v "^warning: Git")
  echo "$gate"
  stalls=$(python rl/stalls.py "rl/runs/$name-final.pt" 2>&1 | grep -v "^warning: Git")
  echo "$stalls"
  panel=""
  if grep -q PROMOTED <<<"$gate"; then
    fails=0; critic=rl/runs/$name/critic.pt; verdict="**Promoted** to champion $(ls rl/runs/ladder-*.pt | wc -l | awk '{print $1-1}')."
    panel=$(python rl/panel.py --check "rl/runs/$name-final.pt" 2>&1 | grep -v "^warning: Git"); panel_ok=$?
    echo "$panel"
    grep -q "PANEL REGRESSION" <<<"$panel" && { verdict="$verdict **Panel regression: stopping (overfitting warning).**"; fails=2; }
  else
    fails=$((fails + 1)); verdict="Not promoted (failed gates in a row: $fails)."
  fi
  { echo; echo "## $name (ladder loop): from the current champion"; echo
    echo "- **Settings:** as ppo-8, seed $n, plus the last three champions kept in the past pool; 4 cards per row in a $four share of games and gate deals; critic warm-up $warmup."
    echo "- **Gate** (4,000 fresh deals per opponent, guard on):"; echo '```'; echo "$gate"; echo '```'
    echo "- **Stall check:** \`$stalls\`"
    [ -n "$panel" ] && { echo "- **Fixed panel** (Medium on fixed deals at 3 and 4 per row, champions 0/3/6):"; echo '```'; echo "$panel"; echo '```'; }
    echo "- **Decision:** $verdict"; } >> RL_LOG.md
  git add RL_LOG.md && git commit -q -m "docs(rl): $name ladder result

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_01KtTszB62fGX2GMXbaoHvx3"
  n=$((n + 1))
done
echo "=== stop: two failed gates in a row, or a panel regression ($(date '+%F %T'))"
{ echo; echo "## Ladder loop stopped: two failed gates in a row, or a panel regression"; } >> RL_LOG.md
git add RL_LOG.md && git commit -q -m "docs(rl): ladder loop stopped

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_01KtTszB62fGX2GMXbaoHvx3"
