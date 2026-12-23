import { MonoCaption, MonoFacing, MonoSheet } from 'ferramenta-family/monografie';

import samples from '../data/diagram-samples.json';
import schemeDark from '../data/diagrams/scheme-dark.svg?raw';
import schemeLight from '../data/diagrams/scheme-light.svg?raw';
import { Drawing } from './drawing';

/** One sequence diagram in the light and the dark scheme. */
export function SchemeSheets() {
  const { schemes } = samples;
  return (
    <figure className="mono-wide fgr-pair">
      <MonoFacing>
        <MonoSheet label="Light" meta="colorScheme: 'light'">
          <div className="fgr-ground fgr-ground-light">
            <Drawing svg={schemeLight} label={`${schemes.description} Light colors.`} />
          </div>
        </MonoSheet>
        <MonoSheet label="Dark" meta="colorScheme: 'dark'">
          <div className="fgr-ground">
            <Drawing svg={schemeDark} label={`${schemes.description} Dark colors.`} />
          </div>
        </MonoSheet>
      </MonoFacing>
      <MonoCaption>
        In both palettes, text reaches a contrast of 4.5 to 1 and lines reach 3 to 1 on the default
        background.
      </MonoCaption>
    </figure>
  );
}
