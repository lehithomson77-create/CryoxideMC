// OxideMC engine (Rust) — C interface. See oxide-core/src/lib.rs.
#ifndef OXIDE_H
#define OXIDE_H

#ifdef __cplusplus
extern "C" {
#endif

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
