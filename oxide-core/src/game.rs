//! A running game: the world, the player, and the two background loops that
//! keep them moving (physics at 20 ticks a second) and drawable (meshes).

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::conn::Writer;
use crate::proto::packets as p;
use crate::world::chunk::{Section, World};
use crate::world::mesh::{build_section, MeshData};
use crate::world::player::{Input, Player};

pub enum MeshOut {
    /// A section's new mesh (empty means remove it). `x`, `y`, `z` are the
    /// section's lowest corner in block coordinates.
    Section { x: i32, y: i32, z: i32, data: MeshData },
    /// Forget every mesh (new dimension, or disconnected).
    ClearAll,
}

pub struct Game {
    pub world: Mutex<World>,
    pub player: Mutex<Player>,
    pub input: Mutex<Input>,
    dirty: Mutex<HashSet<(i32, usize, i32)>>,
    pub meshes: Mutex<VecDeque<MeshOut>>,
    pub running: AtomicBool,
    pub last_tick: Mutex<Instant>,
    writer: Arc<Mutex<Writer>>,
}

impl Game {
    pub fn new(writer: Arc<Mutex<Writer>>, min_y: i32, height: i32) -> Arc<Game> {
        Arc::new(Game {
            world: Mutex::new(World::new(min_y, height)),
            player: Mutex::new(Player::default()),
            input: Mutex::new(Input::default()),
            dirty: Mutex::new(HashSet::new()),
            meshes: Mutex::new(VecDeque::new()),
            running: AtomicBool::new(true),
            last_tick: Mutex::new(Instant::now()),
            writer,
        })
    }

    pub fn send(&self, packet: &[u8]) {
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.send(packet);
        }
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    fn mark(&self, cx: i32, sy: usize, cz: i32) {
        if let Ok(mut d) = self.dirty.lock() {
            d.insert((cx, sy, cz));
        }
    }

    /// Marks every section of a chunk, and the sections of its neighbours
    /// whose edge faces it may now hide or show.
    fn mark_chunk_and_neighbours(&self, cx: i32, cz: i32, count: usize) {
        for sy in 0..count {
            self.mark(cx, sy, cz);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                self.mark(cx + dx, sy, cz + dz);
            }
        }
    }

    pub fn load_chunk(&self, cx: i32, cz: i32, sections: Vec<Option<Section>>) {
        let count;
        {
            let Ok(mut w) = self.world.lock() else { return };
            count = w.section_count();
            w.chunks.insert((cx, cz), crate::world::chunk::Chunk { sections });
        }
        self.mark_chunk_and_neighbours(cx, cz, count);
    }

    pub fn unload_chunk(&self, cx: i32, cz: i32) {
        let (min_y, count) = {
            let Ok(mut w) = self.world.lock() else { return };
            w.unload(cx, cz);
            (w.min_y, w.section_count())
        };
        if let Ok(mut d) = self.dirty.lock() {
            d.retain(|&(x, _, z)| (x, z) != (cx, cz));
        }
        if let Ok(mut m) = self.meshes.lock() {
            for sy in 0..count {
                m.push_back(MeshOut::Section {
                    x: cx * 16,
                    y: min_y + sy as i32 * 16,
                    z: cz * 16,
                    data: MeshData::default(),
                });
            }
        }
    }

    pub fn set_block(&self, x: i32, y: i32, z: i32, state: u16) {
        let (min_y, ok) = {
            let Ok(mut w) = self.world.lock() else { return };
            (w.min_y, w.set_block(x, y, z, state))
        };
        if !ok {
            return;
        }
        let sy = ((y - min_y) >> 4) as usize;
        let (cx, cz) = (x >> 4, z >> 4);
        self.mark(cx, sy, cz);
        let (lx, ly, lz) = (x & 15, (y - min_y) & 15, z & 15);
        if lx == 0 {
            self.mark(cx - 1, sy, cz);
        }
        if lx == 15 {
            self.mark(cx + 1, sy, cz);
        }
        if lz == 0 {
            self.mark(cx, sy, cz - 1);
        }
        if lz == 15 {
            self.mark(cx, sy, cz + 1);
        }
        if ly == 0 && sy > 0 {
            self.mark(cx, sy - 1, cz);
        }
        if ly == 15 {
            self.mark(cx, sy + 1, cz);
        }
    }

    /// A new dimension: empty world, forget all meshes, wait to be placed.
    pub fn reset(&self, min_y: i32, height: i32) {
        if let Ok(mut w) = self.world.lock() {
            *w = World::new(min_y, height);
        }
        if let Ok(mut d) = self.dirty.lock() {
            d.clear();
        }
        if let Ok(mut m) = self.meshes.lock() {
            m.clear();
            m.push_back(MeshOut::ClearAll);
        }
        if let Ok(mut p) = self.player.lock() {
            p.placed = false;
        }
    }

    /// The server moved us: apply it, confirm it, and report where we are.
    pub fn teleport(&self, t: &p::Teleport) {
        let (x, y, z, yaw, pitch, ground) = {
            let Ok(mut pl) = self.player.lock() else { return };
            let rel = |bit: i32| t.relative & (1 << bit) != 0;
            pl.x = if rel(0) { pl.x + t.pos[0] } else { t.pos[0] };
            pl.y = if rel(1) { pl.y + t.pos[1] } else { t.pos[1] };
            pl.z = if rel(2) { pl.z + t.pos[2] } else { t.pos[2] };
            pl.yaw = if rel(3) { pl.yaw + t.yaw } else { t.yaw };
            pl.pitch = if rel(4) { pl.pitch + t.pitch } else { t.pitch };
            pl.vx = if rel(5) { pl.vx + t.delta[0] } else { t.delta[0] };
            pl.vy = if rel(6) { pl.vy + t.delta[1] } else { t.delta[1] };
            pl.vz = if rel(7) { pl.vz + t.delta[2] } else { t.delta[2] };
            pl.prev = (pl.x, pl.y, pl.z);
            pl.placed = true;
            (pl.x, pl.y, pl.z, pl.yaw, pl.pitch, pl.on_ground)
        };
        self.send(&p::accept_teleportation(t.id));
        self.send(&p::move_player_pos_rot(x, y, z, yaw, pitch, ground, false));
    }

    /// Starts the physics and mesh loops.
    pub fn start(self: &Arc<Self>) {
        let g = self.clone();
        thread::spawn(move || g.tick_loop());
        let g = self.clone();
        thread::spawn(move || g.mesh_loop());
    }

    fn tick_loop(&self) {
        let mut next = Instant::now();
        let mut last_input: Option<u8> = None;
        while self.running.load(Ordering::SeqCst) {
            next += Duration::from_millis(50);
            let input = self.input.lock().map(|i| *i).unwrap_or_default();
            let state = {
                let (Ok(world), Ok(mut pl)) = (self.world.lock(), self.player.lock()) else { break };
                pl.tick(&world, input);
                pl.placed.then(|| (pl.x, pl.y, pl.z, pl.yaw, pl.pitch, pl.on_ground, pl.horizontal_collision, pl.sprinting))
            };
            if let Ok(mut t) = self.last_tick.lock() {
                *t = Instant::now();
            }
            if let Some((x, y, z, yaw, pitch, ground, wall, sprinting)) = state {
                let bits = [
                    input.forward > 0.3,
                    input.forward < -0.3,
                    input.strafe < -0.3,
                    input.strafe > 0.3,
                    input.jump,
                    input.sneak,
                    sprinting,
                ];
                let packed = bits.iter().enumerate().fold(0u8, |f, (i, &on)| f | u8::from(on) << i);
                if last_input != Some(packed) {
                    last_input = Some(packed);
                    self.send(&p::player_input(bits[0], bits[1], bits[2], bits[3], bits[4], bits[5], bits[6]));
                }
                self.send(&p::move_player_pos_rot(x, y, z, yaw, pitch, ground, wall));
                self.send(&p::client_tick_end());
            }
            let now = Instant::now();
            if next > now {
                thread::sleep(next - now);
            } else {
                next = now;
            }
        }
    }

    fn mesh_loop(&self) {
        while self.running.load(Ordering::SeqCst) {
            let (pcx, pcz) = self
                .player
                .lock()
                .map(|p| ((p.x.floor() as i32) >> 4, (p.z.floor() as i32) >> 4))
                .unwrap_or((0, 0));
            let batch: Vec<(i32, usize, i32)> = {
                let Ok(mut d) = self.dirty.lock() else { break };
                if d.is_empty() {
                    Vec::new()
                } else {
                    let mut all: Vec<_> = d.iter().copied().collect();
                    all.sort_by_key(|&(x, _, z)| (x - pcx).abs().max((z - pcz).abs()));
                    all.truncate(24);
                    for k in &all {
                        d.remove(k);
                    }
                    all
                }
            };
            if batch.is_empty() {
                thread::sleep(Duration::from_millis(8));
                continue;
            }
            for (cx, sy, cz) in batch {
                let out = {
                    let Ok(w) = self.world.lock() else { return };
                    if !w.chunks.contains_key(&(cx, cz)) || sy >= w.section_count() {
                        continue;
                    }
                    MeshOut::Section {
                        x: cx * 16,
                        y: w.min_y + sy as i32 * 16,
                        z: cz * 16,
                        data: build_section(&w, cx, sy, cz),
                    }
                };
                if let Ok(mut m) = self.meshes.lock() {
                    m.push_back(out);
                }
            }
        }
    }

    /// How far we are between the last tick and the next (0..1).
    pub fn partial_tick(&self) -> f64 {
        self.last_tick
            .lock()
            .map(|t| t.elapsed().as_secs_f64() / 0.05)
            .unwrap_or(1.0)
            .min(1.0)
    }
}
