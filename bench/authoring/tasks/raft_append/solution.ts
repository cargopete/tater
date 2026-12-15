export function append(follower: Follower, request: Request): Outcome {
  if (request.term < follower.term) return { follower, reply: { kind: "StaleTerm", term: follower.term } };
  const { prevIndex, entries } = request;
  const current = { ...follower, term: request.term };
  const reject = (retryFrom: number): Outcome => ({ follower: current, reply: { kind: "Mismatch", retryFrom } });
  if (follower.log.length < prevIndex) return reject(follower.log.length + 1);
  const previous = follower.log[prevIndex - 1];
  if (previous && previous.term !== request.prevTerm) {
    return reject(1 + follower.log.findIndex((entry) => entry.term === previous.term));
  }
  const differs = entries.findIndex((entry, i) => follower.log[prevIndex + i]?.term !== entry.term);
  const log = differs < 0 ? follower.log : [...follower.log.slice(0, prevIndex + differs), ...entries.slice(differs)];
  const matchIndex = prevIndex + entries.length;
  const commit = Math.max(follower.commit, Math.min(request.leaderCommit, matchIndex));
  return { follower: { ...current, log, commit }, reply: { kind: "Accepted", matchIndex } };
}
