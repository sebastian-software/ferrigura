// The synchronous render API waits only on a cold cache. Run fetch on a separate event loop.
import { workerData } from 'node:worker_threads';

const { status, bytes, digest } = workerData;
try {
  const response = await fetch(
    `https://assets.sebastian-software.com/ferrigura/fonts/defaults/1.0.0/${digest}.json`,
    { redirect: 'error', signal: AbortSignal.timeout(30000) }
  );
  if (response.status !== 200 || !response.body) throw new Error(`HTTP ${response.status}`);
  let offset = 0;
  for await (const chunk of response.body) {
    if (chunk.length > bytes.length - offset) throw new Error('oversized font package');
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  if (offset !== bytes.length) throw new Error('incomplete font package');
  Atomics.store(status, 0, 1);
} catch (error) {
  const { written } = new TextEncoder().encodeInto(String(error), bytes.subarray(0, 1024));
  Atomics.store(status, 0, -written || -1);
} finally {
  Atomics.notify(status, 0);
}
