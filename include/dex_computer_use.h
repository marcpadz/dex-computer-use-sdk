#ifndef DEX_COMPUTER_USE_H
#define DEX_COMPUTER_USE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct DexCuHandle DexCuHandle;

/* Status codes */
#define DEX_CU_OK                0
#define DEX_CU_ERR_NULL         -1
#define DEX_CU_ERR_INVALID_ARGS -2
#define DEX_CU_ERR_PERMISSION   -3
#define DEX_CU_ERR_NOT_RUNNING  -4
#define DEX_CU_ERR_UNSUPPORTED  -5
#define DEX_CU_ERR_DRIVER       -6
#define DEX_CU_ERR_PANIC        -99

/* ABI & memory helpers */
uint32_t    dex_cu_abi_version(void);
const char *dex_cu_last_error(void);
void        dex_cu_free_string(char *ptr);
void        dex_cu_free_bytes(uint8_t *ptr, size_t len);

/* Stateful SDK handle API */
DexCuHandle *dex_cu_create(uint32_t max_width, float jpeg_quality, size_t max_image_bytes);
void         dex_cu_destroy(DexCuHandle *handle);
int32_t      dex_cu_start(DexCuHandle *handle);
void         dex_cu_shutdown(DexCuHandle *handle);
char        *dex_cu_health_json(DexCuHandle *handle);
char        *dex_cu_tool_schema_json(DexCuHandle *handle);
char        *dex_cu_execute_json(DexCuHandle *handle, const char *action_name, const char *args_json);
uint8_t     *dex_cu_screenshot_jpeg(DexCuHandle *handle, uint32_t max_width, size_t *out_len);

/* Direct macOS primitives (used by OpenSky via koffi) */
bool     dex_cu_mac_accessibility_trusted(void);
bool     dex_cu_mac_screen_recording_trusted(void);
bool     dex_cu_mac_typing(void);
bool     dex_cu_mac_pressing(void);
uint32_t dex_cu_mac_clicks(void);
uint32_t dex_cu_mac_strokes(void);
int32_t  dex_cu_mac_move(double x, double y);
int32_t  dex_cu_mac_click(double x, double y, uint32_t button, uint32_t count);
int32_t  dex_cu_mac_scroll(int32_t dy);
int32_t  dex_cu_mac_key_raw(uint16_t keycode, bool down, uint64_t flags);
int32_t  dex_cu_mac_type_utf16(const uint16_t *units, size_t len);
int32_t  dex_cu_mac_display_bounds(double *out_x, double *out_y, double *out_w, double *out_h);
int32_t  dex_cu_mac_cursor_position(double *out_x, double *out_y);
uint8_t *dex_cu_mac_capture_display_jpeg(uint32_t max_longest, float quality, size_t max_bytes, size_t *out_len);
uint8_t *dex_cu_mac_capture_region_png(double x, double y, double width, double height, size_t *out_len);
char    *dex_cu_mac_front_app_json(void);

#ifdef __cplusplus
}
#endif

#endif /* DEX_COMPUTER_USE_H */
