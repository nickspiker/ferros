#!/system/bin/sh
# esim-trace.sh on|mark <text>|off|dump <out>: every frame between the AP and the CP in both directions (cpif `txq_write`, the skb in x2, its head at +G#D8 where the SIT header sits; `pass_skb_to_demux`, the skb in x1, its data at +G#E0), the first 1 KiB of each, thru tracefs kprobes (root). The eSIM's ES10 traffic rides these frames thru the modem's SIM interface; the trace is what WATEO.md step 1 learns the framing from. Mirrors tools/aaudio-bench/aoctrace.sh.
T=/sys/kernel/tracing
[ -d $T/events ] || T=/sys/kernel/debug/tracing
case $1 in
on)
  echo 0 > $T/tracing_on; echo > $T/trace; echo 65536 > $T/buffer_size_kb
  grep -qw txq_write /proc/kallsyms && echo "p:esimtx_txq_write txq_write a=+0(+0xd8(%x2)):x32[64] b=+256(+0xd8(%x2)):x32[64] c=+512(+0xd8(%x2)):x32[64] d=+768(+0xd8(%x2)):x32[64]" >> $T/kprobe_events
  grep -qw pass_skb_to_demux /proc/kallsyms && echo "p:esimrx_pass_skb_to_demux pass_skb_to_demux a=+0(+0xe0(%x1)):x32[64] b=+256(+0xe0(%x1)):x32[64] c=+512(+0xe0(%x1)):x32[64] d=+768(+0xe0(%x1)):x32[64]" >> $T/kprobe_events
  for e in $T/events/kprobes/esim*; do echo 1 > $e/enable; done
  echo 1 > $T/tracing_on; cat $T/kprobe_events ;;
mark) echo "$2" > $T/trace_marker ;;
# Removing the events empties the ring of their records: dump first.
off) echo 0 > $T/tracing_on; for e in $T/events/kprobes/esim*; do echo 0 > $e/enable; done; echo > $T/kprobe_events ;;
dump) cat $T/trace > "$2" ;;
esac
