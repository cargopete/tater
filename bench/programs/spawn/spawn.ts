// spawn.ts <task|thread> <batch|roundtrip|parked> <n> <reps>. Modes are described in spawn.py.
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";

const WARMUP = 3;

function expect(total: number, n: number): void {
  if (total !== (n * (n - 1)) / 2) throw new Error(`lost work: ${total} for n=${n}`);
}

// An async function runs inline until its first await, so without one nothing would be scheduled.
async function number(i: number): Promise<number> {
  await null;
  return i;
}

async function taskBatch(n: number): Promise<number> {
  const tasks: Promise<number>[] = [];
  for (let i = 0; i < n; i++) tasks.push(number(i));
  let total = 0;
  for (const task of tasks) total += await task;
  return total;
}

async function taskRoundtrip(n: number): Promise<number> {
  let total = 0;
  for (let i = 0; i < n; i++) total += await number(i);
  return total;
}

async function taskParked(n: number): Promise<number> {
  const gate = new Promise<void>(() => {});
  let started = 0;
  const wait = async (): Promise<void> => {
    started++;
    await gate;
  };
  const tasks: Promise<void>[] = [];
  for (let i = 0; i < n; i++) tasks.push(wait());
  if (started !== n) throw new Error(`only ${started} of ${n} started`);
  return tasks.length;
}

function startWorker(value: number, parked: boolean): { worker: Worker; reply: Promise<number> } {
  const worker = new Worker(new URL(import.meta.url), { workerData: { value, parked } });
  const reply = new Promise<number>((resolve, reject) => {
    worker.once("message", resolve);
    worker.once("error", reject);
  });
  return { worker, reply };
}

async function joined(value: number): Promise<number> {
  const { worker, reply } = startWorker(value, false);
  const exited = new Promise<void>((resolve) => worker.once("exit", () => resolve()));
  const result = await reply;
  await exited;
  return result;
}

async function threadBatch(n: number): Promise<number> {
  const replies = await Promise.all(Array.from({ length: n }, (_, i) => joined(i)));
  return replies.reduce((a, b) => a + b, 0);
}

async function threadRoundtrip(n: number): Promise<number> {
  let total = 0;
  for (let i = 0; i < n; i++) total += await joined(i);
  return total;
}

async function threadParked(n: number): Promise<number> {
  await Promise.all(Array.from({ length: n }, (_, i) => startWorker(i, true).reply));
  return n;
}

async function timed(work: (n: number) => Promise<number>, n: number, reps: number): Promise<number[]> {
  const out: number[] = [];
  for (let rep = 0; rep < WARMUP + reps; rep++) {
    const start = process.hrtime.bigint();
    const total = await work(n);
    const elapsed = Number(process.hrtime.bigint() - start);
    expect(total, n);
    if (rep >= WARMUP) out.push(elapsed / n);
  }
  return out;
}

if (!isMainThread) {
  parentPort?.postMessage(workerData.value);
  if (workerData.parked) parentPort?.on("message", () => {});
} else {
  const [kind, mode, nText, repsText] = process.argv.slice(2);
  const n = Number(nText);
  const thread = kind === "thread";
  if (mode === "parked") {
    const live = n === 0 ? 0 : await (thread ? threadParked(n) : taskParked(n));
    process.stdout.write(JSON.stringify({ live }) + "\n", () => process.exit(0));
  } else if (mode === "batch") {
    console.log(JSON.stringify({ ns: await timed(thread ? threadBatch : taskBatch, n, Number(repsText)) }));
  } else {
    console.log(JSON.stringify({ ns: await timed(thread ? threadRoundtrip : taskRoundtrip, n, Number(repsText)) }));
  }
}
