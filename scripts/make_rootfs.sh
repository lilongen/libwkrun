#!/bin/bash
# Create a minimal ext4 rootfs with Alpine minirootfs for libwkrun testing.
# Run inside Lima or any Linux environment.
set -e

WORKDIR="$HOME/rootfs-build"
mkdir -p "$WORKDIR"
cd "$WORKDIR"

# Download Alpine minirootfs (x86_64 for the WHPX VM)
TARBALL="alpine-minirootfs-3.21.3-x86_64.tar.gz"
if [ ! -f "$TARBALL" ]; then
    echo "Downloading Alpine minirootfs x86_64..."
    wget -q "https://dl-cdn.alpinelinux.org/alpine/v3.21/releases/x86_64/$TARBALL"
fi

# Create 64MB ext4 image
echo "Creating 64MB ext4 image..."
dd if=/dev/zero of=rootfs.ext4 bs=1M count=64 2>/dev/null
mkfs.ext4 -F -q rootfs.ext4

# Mount and extract
echo "Mounting and extracting Alpine..."
sudo mkdir -p /mnt/rootfs
sudo mount -o loop rootfs.ext4 /mnt/rootfs
sudo tar xzf "$TARBALL" -C /mnt/rootfs

# Create init script
cat <<'INITSCRIPT' | sudo tee /mnt/rootfs/init > /dev/null
#!/bin/sh
/bin/mount -t proc proc /proc
/bin/mount -t sysfs sysfs /sys
echo "=== libwkrun Phase 2: Boot SUCCESS ==="
echo "Virtio-blk root filesystem mounted!"
echo "Kernel: $(uname -r)"
echo "Uptime: $(cat /proc/uptime)"
echo "Mount points:"
mount
echo "=== All systems operational ==="
exec /bin/sh
INITSCRIPT
sudo chmod 755 /mnt/rootfs/init

# Ensure /sbin/init exists
sudo ln -sf /init /mnt/rootfs/sbin/init 2>/dev/null || true

# Sync and unmount
sync
sudo umount /mnt/rootfs

echo "rootfs.ext4 created at $WORKDIR/rootfs.ext4"
ls -lh rootfs.ext4
