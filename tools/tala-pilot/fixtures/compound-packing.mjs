// Two connected child cycles separated by an unrouted tile.
export function disconnectedCompounds(enclosed = false) {
  const node = (id, parentId = null, isGroup = false) => ({
    id,
    parentId,
    isGroup,
    shape: 'rect',
    width: isGroup ? 0 : 82,
    height: isGroup ? 0 : 44,
    label: '',
    labelWidth: 0,
    labelHeight: 0,
  });
  const nodes = [
    node('First', null, true),
    ...[0, 1, 2].map((index) => node(`a${index}`, 'First')),
    node('Isolate'),
    node('Second', null, true),
    ...[0, 1, 2].map((index) => node(`b${index}`, 'Second')),
  ];
  const edges = ['a', 'b'].flatMap((group) =>
    [0, 1, 2].map((index) => ({
      id: `${group}${index}`,
      source: `${group}${index}`,
      target: `${group}${(index + 1) % 3}`,
      sourceArrow: false,
      targetArrow: true,
      label: '',
      labelWidth: 0,
      labelHeight: 0,
    }))
  );
  if (enclosed) {
    for (const child of nodes) {
      child.parentId ??= 'Workspace';
    }
    nodes.unshift(node('Workspace', null, true));
  }
  return { nodes, edges };
}

// One child cycle reaches across the outer frame, while its peers can repack.
export function mixedCompound() {
  const graph = disconnectedCompounds(true);
  graph.nodes.push({
    ...graph.nodes.at(-1),
    id: 'External',
    parentId: null,
    width: 50,
    height: 84,
  });
  graph.edges.push({
    ...graph.edges[0],
    id: 'external',
    source: 'a1',
    target: 'External',
    sourceArrow: true,
  });
  return graph;
}

export function mirroredCompound(axis) {
  const graph = mixedCompound();
  graph.edges.at(-1).sourceArrow = false;
  const dimensions =
    axis === 'x'
      ? [
          [138, 78],
          [65, 99],
          [121, 94],
          [128, 94],
          [113, 69],
          [138, 63],
          [75, 90],
          [90, 61],
        ]
      : [
          [56, 113],
          [166, 52],
          [165, 98],
          [56, 107],
          [117, 65],
          [153, 63],
          [141, 43],
          [167, 108],
        ];
  for (const [i, node] of graph.nodes.filter(({ isGroup }) => !isGroup).entries()) {
    [node.width, node.height] = dimensions[i];
  }
  return graph;
}

export function sourceFrame(direction) {
  const names = ['a0', 'a1', 'a2', 'x0', 'x1', 'x2'];
  const dimensions = {
    TB: [
      [55, 86],
      [104, 79],
      [111, 172],
      [129, 118],
      [158, 146],
      [88, 79],
    ],
    BT: [
      [142, 143],
      [123, 41],
      [133, 50],
      [58, 77],
      [102, 74],
      [104, 62],
    ],
    LR: [
      [44, 41],
      [119, 40],
      [95, 101],
      [162, 40],
      [154, 173],
      [54, 160],
    ],
    RL: [
      [105, 103],
      [56, 149],
      [159, 77],
      [109, 179],
      [49, 174],
      [147, 96],
    ],
  }[direction];
  const node = (id, parentId, width, height, isGroup = false) => ({
    id,
    parentId,
    isGroup,
    width,
    height,
    shape: 'rect',
    label: '',
    labelWidth: 0,
    labelHeight: 0,
  });
  const nodes = [
    node('Source', null, 0, 0, true),
    ...names.map((id, i) => node(id, i < 3 ? 'Source' : null, ...dimensions[i])),
  ];
  const connect = [
    ['a0', 'a1'],
    ['a0', 'a2'],
    ['a1', 'a2'],
    ['Source', 'x0'],
    ['Source', 'x1'],
    ['Source', 'x2'],
    ['x0', 'x1'],
    ['x1', 'x2'],
    ['x2', 'x0'],
  ];
  const edges = connect.map(([source, target], index) => ({
    source,
    target,
    id: `e${index}`,
    sourceArrow: false,
    targetArrow: true,
    label: '',
    labelWidth: 0,
    labelHeight: 0,
  }));
  if (direction === 'LR' || direction === 'RL') {
    edges.splice(1, 1);
  }
  return { direction, nodes, edges };
}
