#!/system/bin/sh
# gnss-trace.sh on|mark <text>|off|dump <out>: every packet Android's GNSS driver sends the KEPLER core over SPI (gnssif_spi `gnss_spi_send`: the buffer in x0, its length in x1), whole up to 3 KiB, the length of every read (`gnss_spi_recv`: x1), and what the chip sent (`io_dev_recv_betp`).
# Run as root on the device's own Android; the hv's port trap sees only the packets of 64 bytes and under (docs/GPS.md), and this sees the ones sent by DMA too.
# The words are little-endian u32s of the buffer in order; a packet shorter than the capture is followed by whatever the buffer held, so cut each at its length.
T=/sys/kernel/tracing
[ -d $T/events ] || T=/sys/kernel/debug/tracing
case $1 in
on)
  echo 0 > $T/tracing_on; echo > $T/trace; echo 65536 > $T/buffer_size_kb
  A=""; for i in 0 1 2 3 4 5 6 7 8 9 10 11; do A="$A d$i=+$((i*256))(%x0):x32[64]"; done
  echo "p:gnsstx gnss_spi_send len=%x1:u32$A" >> $T/kprobe_events
  echo "p:gnssrx gnss_spi_recv len=%x1:u32" >> $T/kprobe_events
  # What the chip sent, as the link hands it on whole (`io_dev_recv_betp`: the skb in x2, its length at +G#70, its data pointer at +G#E0).
  grep -qw io_dev_recv_betp /proc/kallsyms && echo "p:gnssin io_dev_recv_betp len=+0x70(%x2):u32$(echo "$A" | sed 's/(%x0)/(+0xe0(%x2))/g')" >> $T/kprobe_events
  for e in $T/events/kprobes/gnss*; do echo 1 > $e/enable; done
  echo 1 > $T/tracing_on; cat $T/kprobe_events ;;
mark) echo "$2" > $T/trace_marker ;;
# Removing the events empties the ring of their records: dump first.
off) echo 0 > $T/tracing_on; for e in $T/events/kprobes/gnss*; do echo 0 > $e/enable; done; echo > $T/kprobe_events ;;
dump) cat $T/trace > "$2" ;;
esac
