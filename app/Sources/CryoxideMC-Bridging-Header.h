// Horizon on iPhone (horizon/cryoxide-horizon), in rust-out/libcryoxide_horizon.a.
#include <stdbool.h>

/// Starts Horizon with its arguments joined by U+001F. Doesn't return while it runs.
int cryoxide_horizon_main(const char *args);
/// Whether Horizon is at its title screen.
void cryoxide_start(void);
bool cryoxide_at_title(void);
/// Signed in: Horizon joins servers as this player (UUID as hex) with this Minecraft token.
bool cryoxide_set_account(const char *name, const char *uuid, const char *token);
/// Signed out.
void cryoxide_clear_account(void);
