import { MonoInstall, type MonoInstallProps } from 'ferramenta-family/monografie';

type Figure = {
  value: number | string;
  label: string;
  href: string;
};

/* The band below the banner: the command first, then the figures. The package's hero sets only
   the figures there, so the page composes the band itself from the package's parts. */
export function Opening({
  figures,
  commands,
}: {
  figures: readonly Figure[];
  commands: MonoInstallProps['commands'];
}) {
  return (
    <div className="mono-edition mono-hero-after">
      <div className="fgr-quick-install">
        {/* The requirements stand with the full installation chapter. */}
        <MonoInstall
          label="Quick installation"
          commands={commands.map(({ value, label, command }) => ({ value, label, command }))}
        />
      </div>
      <ul className="mono-hero-figures">
        {figures.map(({ value, label, href }) => (
          <li key={href}>
            <a href={href}>
              <b>{value}</b>
              <span>{label}</span>
            </a>
          </li>
        ))}
      </ul>
    </div>
  );
}
