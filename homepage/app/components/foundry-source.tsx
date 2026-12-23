import syntax from '../data/source-code-foundry.json';
import { SourceBlock } from './source';

/** Code on the homepage's dark ground. */
export function FoundrySource({ children, label }: { children: string; label: string }) {
  return <SourceBlock sources={syntax} text={children} label={label} />;
}
