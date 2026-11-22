#!/usr/bin/env bash
# For each stalled game in a sim CSV: did any drone advance during the final 10 rounds?
csv=$1; sim=$2
grep ',stalled,' "$csv" | while IFS=, read -r policy seed _; do
	n=$("$sim" --replay "$seed" --policy "$policy" | tac | awk '/-- Round /{r++} r<10' | grep -c advances)
	echo "$policy $([ "$n" -eq 0 ] && echo frozen-drones || echo drones-moving)"
done | sort | uniq -c
