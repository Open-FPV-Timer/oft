//! How hard the Timer is working: connections, what streams lost, how late the executor
//! runs, how much stack is left, Ethernet frames. Counted here, shown as `load` in
//! `/status`. Without them a load test shows only that the Timer stayed up.

use portable_atomic::{AtomicU32, Ordering::Relaxed};
use serde::Serialize;

/// Connections being served now, the most at once since the start, and every one accepted.
static CONNS: AtomicU32 = AtomicU32::new(0);
static CONNS_PEAK: AtomicU32 = AtomicU32::new(0);
static ACCEPTED: AtomicU32 = AtomicU32::new(0);
/// Connections that ended in an error: a reply that could not be written, a request that
/// stopped half way, a peer that went away.
pub static FAILED: AtomicU32 = AtomicU32::new(0);
/// Events streams did not get because they read too slowly (crossings are sent again).
pub static STREAM_MISSED: AtomicU32 = AtomicU32::new(0);
/// Streams closed because the client stopped reading.
pub static STREAM_STALLED: AtomicU32 = AtomicU32::new(0);
/// How late the 2 ms tick has run, µs: the worst of the last full 10 s, and since the start.
static LATE_US: AtomicU32 = AtomicU32::new(0);
static LATE_MAX_US: AtomicU32 = AtomicU32::new(0);
/// The least stack that has been free since start-up finished, bytes, and the least there
/// was during start-up, which builds the Timer's state and is the deepest the stack goes.
static STACK_FREE: AtomicU32 = AtomicU32::new(0);
static STACK_BOOT_FREE: AtomicU32 = AtomicU32::new(0);
/// The room between the static data and the top of RAM, bytes: all the stack there is.
static STACK_SIZE: AtomicU32 = AtomicU32::new(0);

/// Counts one connection for as long as it is served.
pub struct Conn;
impl Conn {
    pub fn new() -> Self {
        let n = CONNS.fetch_add(1, Relaxed) + 1;
        CONNS_PEAK.fetch_max(n, Relaxed);
        ACCEPTED.fetch_add(1, Relaxed);
        Self
    }
}
impl Drop for Conn {
    fn drop(&mut self) {
        CONNS.fetch_sub(1, Relaxed);
    }
}

#[derive(Serialize)]
pub struct LoadJson {
    conns: u32,
    conns_peak: u32,
    conns_max: u32,
    accepted: u32,
    failed: u32,
    stream_missed: u32,
    stream_stalled: u32,
    late_us: u32,
    late_max_us: u32,
    stack_free: u32,
    stack_boot_free: u32,
    stack_size: u32,
    eth_rx: u32,
    eth_tx: u32,
    eth_rx_bad: u32,
    eth_tx_slow: u32,
}

pub fn json() -> LoadJson {
    use embassy_net_wiznet::stats;
    LoadJson {
        conns: CONNS.load(Relaxed),
        conns_peak: CONNS_PEAK.load(Relaxed),
        conns_max: crate::web::WEB_TASK_POOL_SIZE as u32,
        accepted: ACCEPTED.load(Relaxed),
        failed: FAILED.load(Relaxed),
        stream_missed: STREAM_MISSED.load(Relaxed),
        stream_stalled: STREAM_STALLED.load(Relaxed),
        late_us: LATE_US.load(Relaxed),
        late_max_us: LATE_MAX_US.load(Relaxed),
        stack_free: STACK_FREE.load(Relaxed),
        stack_boot_free: STACK_BOOT_FREE.load(Relaxed),
        stack_size: STACK_SIZE.load(Relaxed),
        eth_rx: stats::RX_FRAMES.load(Relaxed),
        eth_tx: stats::TX_FRAMES.load(Relaxed),
        eth_rx_bad: stats::RX_BAD.load(Relaxed),
        eth_tx_slow: stats::TX_SLOW.load(Relaxed),
    }
}

// ---- stack

const PAINT: u32 = 0xACE0_BA5E;

unsafe extern "C" {
    /// The end of the static data in RAM, which is the lowest address the stack may reach.
    /// Not cortex-m-rt's `_stack_end`: with this project's `memory.x` that symbol lands in
    /// flash (writing there stopped the first build with this gauge at boot).
    static __euninit: u32;
}

fn stack_floor() -> *mut u32 {
    let p = core::ptr::addr_of!(__euninit) as usize;
    ((p + 3) & !3) as *mut u32
}

/// Fill the unused stack with a pattern, so that how deep it ever goes can be read back.
/// Call once, first thing in `main`.
pub fn paint_stack() {
    let top = (cortex_m::register::msp::read() as usize - 256) as *mut u32;
    let mut p = stack_floor();
    // Only ever RAM: anything else means the layout is not what this was written for.
    if (p as usize) < 0x2000_0000 || (top as usize) > 0x2008_0000 {
        return;
    }
    while p < top {
        // Safety: between the end of the static data and well below the stack pointer,
        // memory nothing has used yet.
        unsafe {
            p.write_volatile(PAINT);
            p = p.add(1);
        }
    }
    measure_stack();
}

/// Start-up is over: keep what it left free and paint again, so that `stack_free` shows the
/// running Timer and not the one deep moment at the start.
pub fn boot_done() {
    measure_stack();
    STACK_BOOT_FREE.store(STACK_FREE.load(Relaxed), Relaxed);
    paint_stack();
}

/// How much stack has never been used: from the end of the static data up to the lowest
/// address anything has written to.
pub fn measure_stack() {
    let floor = stack_floor() as *const u32;
    let p = cortex_m::register::msp::read() as usize as *const u32;
    if (floor as usize) < 0x2000_0000 || (p as usize) > 0x2008_0000 {
        return;
    }
    // The lowest address anything has written to: the pattern still standing from the
    // bottom up. (Reading down from the stack pointer does not work: a frame with a large
    // buffer it never fills leaves kilobytes of pattern in the middle of the used part.)
    let top = p;
    let mut p = floor;
    let mut free = 0u32;
    // Safety: reads of RAM between the static data and the stack pointer.
    while p < top && unsafe { p.read_volatile() } == PAINT {
        free += 4;
        p = unsafe { p.add(1) };
    }
    STACK_FREE.store(free, Relaxed);
    STACK_SIZE.store((0x2008_0000 - floor as usize) as u32, Relaxed);
}

// ---- executor

/// Measure how late a 2 ms tick fires: time other tasks held the executor. Also re-reads
/// the stack mark every 10 s.
#[embassy_executor::task]
pub async fn late_task() -> ! {
    use embassy_time::{Duration, Instant, Timer};
    const TICK: Duration = Duration::from_millis(2);
    let mut next = Instant::now();
    let (mut worst, mut n) = (0u32, 0u32);
    let mut repainted = false;
    loop {
        next += TICK;
        Timer::at(next).await;
        let now = Instant::now();
        let late = now.saturating_duration_since(next).as_micros().min(u32::MAX as u64) as u32;
        // Far behind (a flash write holds everything for a while): start again from now.
        if late > 100_000 {
            next = now;
        }
        worst = worst.max(late);
        LATE_MAX_US.fetch_max(late, Relaxed);
        n += 1;
        // Two seconds in, from this shallow place: paint again, so that `stack_free` shows
        // the running Timer. (`boot_done` runs deep inside `main`, and paints little.)
        if !repainted && n == 1000 {
            repainted = true;
            paint_stack();
        }
        if n == 5000 {
            LATE_US.store(worst, Relaxed);
            (worst, n) = (0, 0);
            measure_stack();
        }
    }
}
