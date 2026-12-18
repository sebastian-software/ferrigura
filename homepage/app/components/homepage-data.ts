import { family } from 'ferramenta-family/registry';

/* Facts the homepage's chapters share: the registry entry and number formatting. */

const member = family.find((entry) => entry.name === 'ferrigura');
if (member === undefined) throw new Error('Ferrigura is missing from the family registry.');
export const tool = member;

export const grouped = (value: number) => value.toLocaleString('en-US');
