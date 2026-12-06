// OxideMC engine (Rust) — C interface. See oxide-core/src/lib.rs.
#ifndef OXIDE_H
#define OXIDE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// One section's mesh. clear_all != 0: forget every mesh. index_count == 0:
/// remove the section at (x, y, z). Vertices are 16 bytes: float x, y, z
/// (inside the section) then RGBA bytes. Free with oxide_free_mesh(handle).
typedef struct {
    int32_t x, y, z;
    int32_t clear_all;
    uint32_t vertex_count;
    uint32_t index_count;
    uint32_t opaque_index_count;
    const uint8_t *vertices;
    const uint32_t *indices;
    uint64_t handle;
} OxideMesh;

/// Takes the next mesh into *out. Returns 1, or 0 when there is none.
int32_t oxide_next_mesh(OxideMesh *out);
void oxide_free_mesh(uint64_t handle);

/// This frame's view-projection matrix (16 floats, column-major, relative to
/// the eye) and eye position (3 doubles). Returns 1 when in a world.
int32_t oxide_camera(float aspect, float *matrix, double *eye);

/// Touch controls: forward/strafe -1..1 (forward, right positive), flags 0/1.
void oxide_input(float forward, float strafe, int32_t jump, int32_t sneak, int32_t sprint);
/// Turns the camera by degrees (positive pitch looks down).
void oxide_look(float dyaw, float dpitch);
/// Selects a hotbar slot, 0..8.
void oxide_select_slot(int32_t slot);

/// The block texture atlas (RGBA), if it changed since version `known`.
/// Returns the current version (0: none yet); fills the out values only when
/// it is newer than `known`. The pixels stay valid until the next call.
uint64_t oxide_atlas(uint64_t known, uint32_t *width, uint32_t *height, const uint8_t **pixels);
/// The item icon atlas (RGBA; 32×32 icons in item-id order, `columns` per
/// row), or NULL before the game's files are loaded. Valid until the next call.
const uint8_t *oxide_item_atlas(uint32_t *width, uint32_t *height, uint32_t *columns);
/// 1: finger down to break or attack (hold), 2: finger lifted, 3: tap to
/// use/place, 5: start or stop flying.
void oxide_action(int32_t kind);
/// Box meshes for mobs, players and items: plain triangles of 24-byte
/// vertices, relative to the eye. Returns the vertex count.
uint32_t oxide_entity_mesh(const uint8_t **vertices);
/// Name tags of players in view: JSON [{x, y, name}] with x, y in 0..1
/// across the screen (y down), or NULL. Free with oxide_free.
char *oxide_name_tags(float aspect);
/// How bright the sky is now (about 0.2 at night to 1 at noon).
float oxide_daylight(void);
/** The dimension we're in: 0 overworld, 1 Nether, 2 End (for the sky). */
int32_t oxide_dimension(void);
/// Progress of the block being broken, 0..1, or -1 when not breaking.
float oxide_break_progress(void);
/// 1 when the crosshair is on a block, whose x, y, z go into pos[3].
int32_t oxide_target(int32_t *pos);

/// Runs a JSON command, e.g. {"cmd":"chat","text":"hi"}.
void oxide_send(const char *json);

/// The next JSON event, or NULL when there is none. Free with oxide_free.
char *oxide_poll(void);

/// Frees a string returned by oxide_poll or oxide_version.
void oxide_free(char *s);

/// The Minecraft: Java Edition version the engine speaks, e.g. "26.3".
char *oxide_version(void);

#ifdef __cplusplus
}
#endif

#endif
