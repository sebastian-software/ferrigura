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
