#!/bin/bash
# Create a minimal initramfs with virtio modules for libwkrun kernel boot.
# Downloads the latest Alpine LTS kernel and matching modules.
# Must run in a Linux environment.
set -e

WORKDIR="$HOME/initramfs-build"
INITRAMFS_DIR="$WORKDIR/initramfs"
OUTPUT="$WORKDIR/initramfs.cpio.gz"
KERNEL_OUTPUT="$WORKDIR/vmlinuz-lts"

rm -rf "$WORKDIR"
mkdir -p "$WORKDIR"
cd "$WORKDIR"

# Find the latest Alpine LTS kernel version
echo "Fetching Alpine package index..."
wget -q "https://dl-cdn.alpinelinux.org/alpine/v3.21/main/x86_64/APKINDEX.tar.gz" -O APKINDEX.tar.gz
tar xzf APKINDEX.tar.gz APKINDEX

KVER_FULL=$(grep -A1 "^P:linux-lts$" APKINDEX | grep "^V:" | head -1 | cut -d: -f2)
echo "Latest linux-lts version: $KVER_FULL"

# Extract kernel version string used in module paths (e.g., 6.12.80-0-lts)
# Alpine version: 6.12.80-r0 -> kernel version: 6.12.80-0-lts
KVER_BASE=$(echo "$KVER_FULL" | sed 's/-r[0-9]*$//')
KVER="${KVER_BASE}-0-lts"
echo "Module path version: $KVER"

# Download the kernel package (contains vmlinuz-lts)
echo "Downloading linux-lts kernel..."
wget -q "https://dl-cdn.alpinelinux.org/alpine/v3.21/main/x86_64/linux-lts-${KVER_FULL}.apk" -O linux-lts.apk

# Extract vmlinuz
mkdir -p kernel-extract
cd kernel-extract
tar xzf ../linux-lts.apk 2>/dev/null || true
if [ -f boot/vmlinuz-lts ]; then
    cp boot/vmlinuz-lts "$KERNEL_OUTPUT"
    echo "Kernel extracted: $(ls -lh "$KERNEL_OUTPUT" | awk '{print $5}')"
else
    echo "ERROR: vmlinuz-lts not found in kernel package"
    find . -name "vmlinuz*" 2>/dev/null
    exit 1
fi
cd "$WORKDIR"

# Download the modules package
echo "Downloading kernel modules..."
wget -q "https://dl-cdn.alpinelinux.org/alpine/v3.21/main/x86_64/linux-lts-${KVER_FULL}.apk" -O modules.apk

# Extract modules
mkdir -p mod-extract
cd mod-extract
tar xzf ../modules.apk 2>/dev/null || true

# Find modules base
MODBASE="lib/modules/$KVER"
echo "Looking for modules in: $MODBASE"
if [ ! -d "$MODBASE" ]; then
    echo "Module directory not found. Available:"
    find lib/modules -maxdepth 1 -type d 2>/dev/null || true
    # Try alternative pattern
    MODBASE=$(find lib/modules -maxdepth 1 -type d | grep -v "^lib/modules$" | head -1)
    echo "Using: $MODBASE"
fi

# Build initramfs directory tree
echo "Building initramfs..."
mkdir -p "$INITRAMFS_DIR"/{bin,dev,lib/modules,proc,sys,mnt/root,sbin}

# Copy required modules
for mod_name in virtio.ko virtio_ring.ko virtio_mmio.ko; do
    src="$MODBASE/kernel/drivers/virtio/$mod_name"
    if [ -f "${src}.gz" ]; then
        gunzip -c "${src}.gz" > "$INITRAMFS_DIR/lib/modules/$mod_name"
        echo "  Extracted: $mod_name (from .gz)"
    elif [ -f "$src" ]; then
        cp "$src" "$INITRAMFS_DIR/lib/modules/$mod_name"
        echo "  Copied: $mod_name"
    else
        echo "  WARNING: $mod_name not found at $src or ${src}.gz"
        find "$MODBASE" -name "${mod_name}*" 2>/dev/null
    fi
done

# virtio_blk is under block/
src="$MODBASE/kernel/drivers/block/virtio_blk.ko"
if [ -f "${src}.gz" ]; then
    gunzip -c "${src}.gz" > "$INITRAMFS_DIR/lib/modules/virtio_blk.ko"
    echo "  Extracted: virtio_blk.ko (from .gz)"
elif [ -f "$src" ]; then
    cp "$src" "$INITRAMFS_DIR/lib/modules/virtio_blk.ko"
    echo "  Copied: virtio_blk.ko"
else
    echo "  WARNING: virtio_blk.ko not found"
    find "$MODBASE" -name "virtio_blk*" 2>/dev/null
fi

cd "$WORKDIR"
echo "Modules collected:"
ls -lh "$INITRAMFS_DIR/lib/modules/"

# Download busybox static x86_64
echo "Downloading busybox static x86_64..."
wget -q "https://busybox.net/downloads/binaries/1.35.0-x86_64-linux-musl/busybox" -O "$INITRAMFS_DIR/bin/busybox"
chmod +x "$INITRAMFS_DIR/bin/busybox"

# Create symlinks
cd "$INITRAMFS_DIR/bin"
for cmd in sh mount umount insmod mkdir cat echo sleep switch_root ls; do
    ln -sf busybox "$cmd"
done
cd "$WORKDIR"

# Create init script
cat > "$INITRAMFS_DIR/init" << 'INITEOF'
#!/bin/sh
echo "[initramfs] Starting..."

/bin/mount -t proc proc /proc
/bin/mount -t sysfs sysfs /sys
/bin/mount -t devtmpfs devtmpfs /dev

echo "[initramfs] Loading virtio modules..."
/bin/insmod /lib/modules/virtio.ko
/bin/insmod /lib/modules/virtio_ring.ko
/bin/insmod /lib/modules/virtio_mmio.ko
/bin/insmod /lib/modules/virtio_blk.ko

# Brief wait for device
/bin/sleep 1

echo "[initramfs] Block devices:"
/bin/ls -la /dev/vd* 2>/dev/null || echo "  No vd* devices"

# Parse root= from cmdline
ROOT_DEV=""
for param in $(cat /proc/cmdline); do
    case "$param" in
        root=*) ROOT_DEV="${param#root=}" ;;
    esac
done

if [ -z "$ROOT_DEV" ]; then
    echo "[initramfs] ERROR: No root= found in cmdline"
    exec /bin/sh
fi

echo "[initramfs] Mounting root: $ROOT_DEV"
/bin/mount -t ext4 "$ROOT_DEV" /mnt/root

if [ $? -ne 0 ]; then
    echo "[initramfs] ERROR: mount failed"
    exec /bin/sh
fi

echo "[initramfs] Root mounted, switching..."
/bin/umount /proc
/bin/umount /sys

exec /bin/switch_root /mnt/root /init
INITEOF
chmod +x "$INITRAMFS_DIR/init"

# Create cpio archive
echo "Creating initramfs cpio..."
cd "$INITRAMFS_DIR"
find . | cpio -o -H newc 2>/dev/null | gzip > "$OUTPUT"

echo ""
echo "=== Done ==="
echo "Kernel:    $KERNEL_OUTPUT ($(ls -lh "$KERNEL_OUTPUT" | awk '{print $5}'))"
echo "Initramfs: $OUTPUT ($(ls -lh "$OUTPUT" | awk '{print $5}'))"
