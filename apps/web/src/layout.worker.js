import { force, grouped } from './layout.js';
onmessage = ({ data: { id, job, args } }) => {
  const p = job === 'force' ? force(...args) : grouped(...args);
  postMessage({ id, p }, [p.buffer]);
};
