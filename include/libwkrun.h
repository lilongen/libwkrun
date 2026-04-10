/*
 * libwkrun — Windows-native libkrun-compatible VMM library
 *
 * C API header. Function signatures mirror libkrun where possible.
 * Prefix: wkrun_ (instead of krun_)
 */

#ifndef LIBWKRUN_H
#define LIBWKRUN_H

#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Disk format constants (matching libkrun) */
#define WKRUN_DISK_FORMAT_RAW   0
#define WKRUN_DISK_FORMAT_QCOW2 1

/* Log level constants */
#define WKRUN_LOG_ERROR 1
#define WKRUN_LOG_WARN  2
#define WKRUN_LOG_INFO  3
#define WKRUN_LOG_DEBUG 4
#define WKRUN_LOG_TRACE 5

/* Context management */
int32_t wkrun_create_ctx(void);
int32_t wkrun_free_ctx(uint32_t ctx_id);

/* VM configuration */
int32_t wkrun_set_vm_config(uint32_t ctx_id, uint8_t num_vcpus, uint32_t ram_mib);
int32_t wkrun_set_root(uint32_t ctx_id, const char *root_path);
int32_t wkrun_set_kernel(uint32_t ctx_id, const char *kernel_path,
                          uint32_t format, const char *initramfs,
                          const char *cmdline);

/* Filesystem and storage */
int32_t wkrun_add_virtiofs(uint32_t ctx_id, const char *tag, const char *host_path);
int32_t wkrun_add_disk2(uint32_t ctx_id, const char *block_id,
                         const char *disk_path, uint32_t format, bool read_only);

/* Host-guest communication */
int32_t wkrun_add_vsock_port2(uint32_t ctx_id, uint32_t port,
                               const char *filepath, bool listen);

/* Execution */
int32_t wkrun_set_exec(uint32_t ctx_id, const char *exec_path,
                        const char **argv, const char **envp);
int32_t wkrun_set_env(uint32_t ctx_id, const char **envp);
int32_t wkrun_set_workdir(uint32_t ctx_id, const char *workdir);

/* Console */
int32_t wkrun_set_console_output(uint32_t ctx_id, const char *filepath);
int32_t wkrun_get_console_output(uint32_t ctx_id, char *buf, uint32_t buf_size);

/* Resource limits (format: "RESOURCE=CUR:MAX", null-terminated array) */
int32_t wkrun_set_rlimits(uint32_t ctx_id, const char *const rlimits[]);

/* UID/GID (no-op on Windows) */
int32_t wkrun_setuid(uint32_t ctx_id, uint32_t uid);
int32_t wkrun_setgid(uint32_t ctx_id, uint32_t gid);

/* GPU (no-op, headless) */
int32_t wkrun_set_gpu_options(uint32_t ctx_id, uint32_t flags);

/* Logging */
void wkrun_init_logging(void);
int32_t wkrun_set_log_level(uint32_t level);

/* Networking */
int32_t wkrun_add_net(uint32_t ctx_id, const char *socket_path, const uint8_t *mac);

/* VM lifecycle */
int32_t wkrun_start(uint32_t ctx_id);        /* Non-blocking start */
int32_t wkrun_wait(uint32_t ctx_id);         /* Block until VM exits */
int32_t wkrun_stop(uint32_t ctx_id);         /* Force-stop VM */
int32_t wkrun_start_enter(uint32_t ctx_id);  /* Start + wait (libkrun compat) */

#ifdef __cplusplus
}
#endif

#endif /* LIBWKRUN_H */
