// The requests held until the library opens (src-tauri/src/launch.rs), and files dropped here.
export type Launch =
  | { kind: 'open'; id: string; highlight: string; find: string }
  | { kind: 'cite'; doi: string; arxiv: string; reference: string }
  | { kind: 'file'; path: string; attachTo?: string };

export function dropped(paths: string[], paper: string | null): Launch[] {
  // Only a single PDF can be meant for the paper under the pointer.
  if (paper && paths.length === 1 && /\.pdf$/i.test(paths[0])) {
    return [{ kind: 'file', path: paths[0], attachTo: paper }];
  }
  return paths.filter((p) => /\.(pdf|bib|ris)$/i.test(p)).map((path) => ({ kind: 'file', path }));
}

/** Finish one import (including its folder question) before asking about the next, even
 *  when the file manager launches Lunta once per file. */
export function launchQueue(open: (request: Launch) => Promise<void>, failed: (error: unknown) => void) {
  let tail = Promise.resolve();
  return (requests: Launch[]) => {
    for (const request of requests) tail = tail.then(() => open(request)).catch(failed);
    return tail;
  };
}
