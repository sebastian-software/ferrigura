import { readFileSync } from 'node:fs';

export const orientationFixtures = JSON.parse(
  readFileSync(
    new URL(
      '../../../crates/ferrigura-tala/src/placement_axes/selected-orientation.json',
      import.meta.url
    ),
    'utf8'
  )
);
export function measured({ direction, frame = 'frame', frameDirection, members, peers, edges }) {
  const node = (id, width, height, parentId = null, isGroup = false, direction = null) => ({
    id,
    width,
    height,
    parentId,
    isGroup,
    direction,
    shape: 'rect',
    label: '',
    labelWidth: 0,
    labelHeight: 0,
  });
  return {
    direction,
    nodes: [
      ...(members.length ? [node(frame, 0, 0, null, true, frameDirection)] : []),
      ...members.map(([id, width, height]) => node(id, width, height, frame)),
      ...peers.map(([id, width, height]) => node(id, width, height)),
    ],
    edges: edges.map(([source, target], index) => ({
      id: `e${index}`,
      source,
      target,
      sourceArrow: false,
      targetArrow: true,
      label: '',
      labelWidth: 0,
      labelHeight: 0,
    })),
  };
}
