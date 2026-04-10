#!/bin/bash
# Rebuild the initramfs with updated init script (no sleep).
set -e

WORKDIR="$HOME/initramfs-build"
INITRAMFS_DIR="$WORKDIR/initramfs"
OUTPUT="$WORKDIR/initramfs.cpio.gz"

# Update init script - remove sleep, add more debug
cat > "$INITRAMFS_DIR/init" << 'INITEOF'
#!/bin/sh
echo "[initramfs] Starting..."

/bin/mount -t proc proc /proc
/bin/mount -t sysfs sysfs /sys
/bin/mount -t devtmpfs devtmpfs /dev

echo "[initramfs] Loading virtio modules..."
/bin/insmod /lib/modules/virtio.ko && echo "[initramfs] loaded virtio.ko"
/bin/insmod /lib/modules/virtio_ring.ko && echo "[initramfs] loaded virtio_ring.ko"

# Parse virtio_mmio.device= from cmdline to pass explicitly to insmod
# (insmod does NOT process kernel cmdline params — only built-in drivers do)
MMIO_DEVICE=""
for param in $(/bin/cat /proc/cmdline); do
    case "$param" in
        virtio_mmio.device=*) MMIO_DEVICE="${param#virtio_mmio.}" ;;
    esac
done

if [ -n "$MMIO_DEVICE" ]; then
    echo "[initramfs] virtio_mmio param: $MMIO_DEVICE"
    /bin/insmod /lib/modules/virtio_mmio.ko "$MMIO_DEVICE" && echo "[initramfs] loaded virtio_mmio.ko"
else
    /bin/insmod /lib/modules/virtio_mmio.ko && echo "[initramfs] loaded virtio_mmio.ko (no device param)"
fi

/bin/insmod /lib/modules/virtio_blk.ko && echo "[initramfs] loaded virtio_blk.ko"

echo "[initramfs] Block devices:"
/bin/ls /dev/vd* 2>/dev/null || echo "[initramfs] No vd* devices found"

echo "[initramfs] /dev contents:"
/bin/ls /dev/ 2>/dev/null

# Parse root= from cmdline
ROOT_DEV=""
for param in $(/bin/cat /proc/cmdline); do
    case "$param" in
        root=*) ROOT_DEV="${param#root=}" ;;
    esac
done

if [ -z "$ROOT_DEV" ]; then
    echo "[initramfs] ERROR: No root= found"
    exec /bin/sh
fi

echo "[initramfs] Mounting root: $ROOT_DEV"
/bin/mount -t ext4 "$ROOT_DEV" /mnt/root

if [ $? -ne 0 ]; then
    echo "[initramfs] ERROR: mount failed"
    echo "[initramfs] Available devices:"
    /bin/ls -la /dev/vd* 2>/dev/null || echo "  No vd* found"
    /bin/ls /dev/ 2>/dev/null
    exec /bin/sh
fi

echo "[initramfs] Root mounted, switching..."
/bin/umount /proc 2>/dev/null
/bin/umount /sys 2>/dev/null

exec /bin/switch_root /mnt/root /init
INITEOF
chmod +x "$INITRAMFS_DIR/init"

# Rebuild cpio
cd "$INITRAMFS_DIR"
find . | cpio -o -H newc 2>/dev/null | gzip > "$OUTPUT"

echo "Initramfs rebuilt: $(ls -lh "$OUTPUT" | awk '{print $5}')"
