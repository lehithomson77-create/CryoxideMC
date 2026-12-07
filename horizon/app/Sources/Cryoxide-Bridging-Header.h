// CryoxideMC's own engine library (oxide-core) and the new game engine's door
// (horizon/cryoxide-horizon), both in libcryoxide_horizon.a.
#include "oxide.h"
#include <stdbool.h>

/// Starts the game with its arguments joined by U+001F. Doesn't return while it runs.
int cryoxide_horizon_main(const char *args);
/// Plays the world in saves/<folder>.
void cryoxide_open_world(const char *folder);
/// Makes a world called name in saves and plays it; returns its folder (free it).
char *cryoxide_create_world(const char *saves, const char *name, const char *seed, bool creative);
/// Joins a server (host or host:port) as name.
void cryoxide_connect(const char *address, const char *name);
/// The worlds in saves as JSON (free it).
char *cryoxide_list_worlds(const char *saves);
/// The launcher's sign-in changed.
void cryoxide_account_changed(void);
/// Whether the game is at its title screen.
bool cryoxide_at_title(void);
/// Frees a string from the functions above.
void cryoxide_free(char *p);
