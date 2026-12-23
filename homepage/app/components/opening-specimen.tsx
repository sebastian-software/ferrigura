import { useState } from 'ardo/react';
import { MonoSubBar, MonoWide } from 'ferramenta-family/monografie';

import samples from '../data/diagram-samples.json';
import releaseSvg from '../data/diagrams/release.svg?raw';
import { DiagramStage, Drawing } from './drawing';
import { urlOf } from './drawing-files';
import { FoundrySource } from './foundry-source';

type Ground = 'dark' | 'light';

/**
 * The page's first drawing beside its text. The switch changes nothing but the
 * CSS `color-scheme` around one unchanged SVG.
 */
export function OpeningSpecimen() {
  const [ground, setGround] = useState<Ground>('dark');
  const { example } = samples;
  return (
    <MonoWide className="fgr-opening">
      <MonoSubBar<Ground>
        label="Page color scheme"
        options={[
          { id: 'dark', label: 'On a dark page' },
          { id: 'light', label: 'On a light page' },
        ]}
        value={ground}
        onChange={setGround}
        link={{ href: urlOf(example.file), label: 'Open the SVG file →' }}
      />
      <DiagramStage
        leftTitle="Mermaid"
        leftMeta={`${example.id}.mmd`}
        leftBody={<FoundrySource label="Release diagram text">{example.source}</FoundrySource>}
        rightTitle="SVG"
        rightMeta={example.file}
        rightBody={
          <div className={ground === 'light' ? 'fgr-ground fgr-ground-light' : 'fgr-ground'}>
            <Drawing svg={releaseSvg} label={example.description} />
          </div>
        }
        caption={
          <>
            Rendered once, at build time, with <code>{"{ colorScheme: 'auto' }"}</code>. The switch
            changes the pane&rsquo;s CSS <code>color-scheme</code>; the SVG stays the same.
          </>
        }
      />
    </MonoWide>
  );
}
