// Same shared builtin registry as the direct-connection workload; no driver patches.
const cfg = process.env;
const mode = cfg.BENCH_DRIVER;
const count = Number(cfg.BENCH_CONNECTIONS || 1000);
const options = {
  host: '127.0.0.1',
  port: Number(cfg.BENCH_PORT),
  password: cfg.BENCH_PASSWORD,
};
const ssl = cfg.BENCH_TLS === '1' ? { rejectUnauthorized: true } : undefined;
const size = 16;
const state = value => cavettoEmit(JSON.stringify([['text', 2, JSON.stringify(value)]]));
cavettoEmit(JSON.stringify([['create', 1, 'fragment', '', ''], ['create', 2, 'text', '', 'pending'], ['insert', 1, 2, null]]));

async function openPool() {
  if (mode === 'redis') {
    const pool = require('redis').createClientPool({
      password: options.password,
      socket: { host: options.host, port: options.port, tls: Boolean(ssl), rejectUnauthorized: true, reconnectStrategy: false },
    }, { minimum: 1, maximum: size });
    pool.on('error', () => {});
    await pool.connect();
    return { query: () => pool.ping(), close: () => pool.close(), expected: 'PONG' };
  }
  if (mode === 'pg') {
    const pool = new (require('pg').Pool)({
      ...options, user: 'lab', database: 'postgres', ssl, max: size, connectionTimeoutMillis: 15000,
    });
    pool.on('error', () => {});
    return { query: async () => String((await pool.query('SELECT 42 AS value')).rows[0].value), close: () => pool.end(), expected: '42' };
  }
  if (mode === 'mysql2') {
    const pool = require('mysql2/promise').createPool({
      ...options, user: 'lab', database: 'lab', ssl, connectionLimit: size, waitForConnections: true, disableEval: true,
    });
    return { query: async () => String((await pool.query('SELECT 42 AS value'))[0][0].value), close: () => pool.end(), expected: '42' };
  }
  throw Error('unknown pool workload');
}

(async () => {
  let pool;
  try {
    const start = performance.now();
    pool = await openPool();
    const connect_ms = performance.now() - start;
    const waves = [];
    for (let i = 0; i < 2; i++) {
      const begin = performance.now();
      const results = await Promise.all(Array.from({ length: count }, () => pool.query()));
      if (!results.every(value => value === pool.expected)) throw Error('pool query mismatch');
      waves.push(performance.now() - begin);
    }
    await pool.close();
    state({ status: 'PASS', workload: 'pool', driver: mode, pool_limit: size, requests_per_wave: count, query_ms: waves, connect_ms });
  } catch (e) {
    state({ status: 'FAIL', workload: 'pool', error: String(e), stack: e.stack });
    if (pool) await pool.close().catch(() => {});
  }
})();
