import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve, join } from 'node:path';
import { createHash } from 'node:crypto';
import { pathToFileURL } from 'node:url';

const hash = path => createHash('sha256').update(readFileSync(path)).digest('hex');
const literal = value => `@"${value.replaceAll('"', '""')}"`;

function installerExitCodes(hooks) {
  const source = readFileSync(resolve('src-tauri', hooks), 'utf8');
  const names = {
    ControllerRunningExitCode: 'CCC_EXIT_CONTROLLER_RUNNING',
    ProcessCheckFailedExitCode: 'CCC_EXIT_PROCESS_CHECK_FAILED',
  };
  const codes = Object.fromEntries(Object.entries(names).map(([field, macro]) => {
    const matches = [...source.matchAll(new RegExp(`^!define[ \\t]+${macro}[ \\t]+(\\d+)[ \\t]*$`, 'gm'))];
    const code = Number(matches[0]?.[1]);
    if (matches.length !== 1 || code < 3 || code > 255) throw new Error(`Invalid installer exit code: ${macro}`);
    return [field, code];
  }));
  if (new Set(Object.values(codes)).size !== Object.keys(codes).length) throw new Error('Duplicate installer exit codes.');
  return codes;
}

export function prepareInstaller(engine, applicationPayload, directory, pawnIoSetup) {
  const config = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
  const pkg = JSON.parse(readFileSync('package.json', 'utf8'));
  const pawnIoManifest = JSON.parse(readFileSync('src-tauri/resources/drivers/pawnio/manifest.json', 'utf8'));
  if (!/^\d+\.\d+\.\d+$/.test(config.version) || config.version !== pkg.version)
    throw new Error('Installer package and Tauri versions must match and use three numeric components.');
  if (hash(pawnIoSetup) !== pawnIoManifest.sha256)
    throw new Error('PawnIO installer digest does not match the pinned manifest.');
  if (!Array.isArray(pawnIoManifest.materials) || pawnIoManifest.materials.length === 0)
    throw new Error('PawnIO manifest is missing bundled source and license materials.');
  for (const material of pawnIoManifest.materials) {
    if (!/^[a-f0-9]{64}$/.test(material.sha256)
      || hash(resolve('src-tauri/resources', material.path)) !== material.sha256)
      throw new Error(`PawnIO material digest does not match the pinned manifest: ${material.path}`);
  }
  const mainWindow = config.app.windows.find(window => window.label === 'main');
  if (!mainWindow?.title) throw new Error('Missing controller window title.');
  const exitCodes = installerExitCodes(config.bundle.windows.nsis.installerHooks);
  const source = readFileSync('src/styles/tokens.css', 'utf8');
  function readToken(name, seen = new Set()) {
    const value = source.match(new RegExp(`--ccc-${name}:\\s*([^;]+);`))?.[1];
    if (!value || seen.has(name)) throw new Error(`Invalid installer token: ${name}`);
    seen.add(name);
    const alias = /^var\(--ccc-([\w-]+)\)$/.exec(value);
    return alias ? readToken(alias[1], seen) : value;
  }
  const colors = {
    Surface: 'surface', MutedSurface: 'surface-muted', Ink: 'text', Muted: 'text-muted',
    Hairline: 'hairline', FieldEdge: 'field-edge', Error: 'error',
    Glass: 'glass', GlassHover: 'glass-hover', GlassPress: 'glass-press', GlassEdge: 'glass-edge',
    PrimaryGlass: 'primary-glass', PrimaryHover: 'primary-hover', PrimaryPress: 'primary-press',
    PrimaryEdge: 'primary-edge', OnAction: 'text', ActionFill: 'action-fill', ProgressTrack: 'progress-track',
  };
  const brushes = Object.entries(colors).map(([name, token]) => {
    return `  <SolidColorBrush x:Key="${name}" Color="${wpfColor(readToken(`installer-${token}`))}" />`;
  });
  const metrics = Object.entries({ MotionDistance: ['space-4', 'px'], ControlHeight: ['control-height', 'px'],
    UtilityTextSize: ['text-md', 'px'], ActionTextSize: ['text-xl', 'px'], ProgressHeight: ['space-2', 'px'],
    ButtonBlurRadius: ['installer-button-blur', 'px'],
    MotionMilliseconds: ['motion', 'ms'], FastMotionMilliseconds: ['motion-fast', 'ms'] }).map(([name, [token, unit]]) => {
    const value = new RegExp(`^(\\d+)${unit}$`).exec(readToken(token))?.[1];
    if (!value) throw new Error(`Missing installer metric: ${token}`);
    return `  <sys:Double x:Key="${name}">${value}</sys:Double>`;
  });
  const corners = Object.entries({ WindowCorner: 'radius-card', ControlCorner: 'radius-control',
    ActionCorner: 'radius-full' }).map(([name, token]) => {
    const value = /^(\d+)px$/.exec(readToken(token))?.[1];
    if (!value) throw new Error(`Missing installer corner: ${token}`);
    return `  <CornerRadius x:Key="${name}">${value}</CornerRadius>`;
  });
  mkdirSync(directory, { recursive: true });
  writeFileSync(join(directory, 'Palette.xaml'), `<ResourceDictionary xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
 xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" xmlns:sys="clr-namespace:System;assembly=mscorlib">\n${[...brushes, ...metrics, ...corners].join('\n')}\n</ResourceDictionary>\n`);
  const fields = {
    ProductName: config.productName, Version: config.version, ApplicationFileStem: pkg.name,
    ControllerWindowTitle: mainWindow.title,
    InterfaceFontStack: wpfFontStack(readToken('font-default')), PathFontStack: wpfFontStack(readToken('font-mono')),
    EngineSha256: hash(engine), ApplicationSha256: hash(applicationPayload),
    PawnIoVersion: pawnIoManifest.version, PawnIoSetupSha256: pawnIoManifest.sha256,
    PawnIoInstallArguments: pawnIoManifest.installArguments,
    PawnIoRebootRequiredExitCode: pawnIoManifest.rebootRequiredExitCode,
    ...exitCodes,
  };
  const constants = Object.entries(fields).map(([name, value]) => typeof value === 'number'
    ? `        internal const int ${name} = ${value};`
    : `        internal const string ${name} = ${literal(value)};`);
  writeFileSync(join(directory, 'Product.cs'), `using System.Reflection;
[assembly: AssemblyVersion("${config.version}.0")]
[assembly: AssemblyFileVersion("${config.version}.0")]
[assembly: AssemblyInformationalVersion("${config.version}")]
[assembly: AssemblyProduct(${literal(config.productName)})]
namespace ColorfulControlCenter.Installer {
    internal static class Product {
${constants.join('\n')}
    }
}\n`);
  return fields;
}

function wpfFontStack(value) {
  const systemFamilies = { 'system-ui': 'Segoe UI', 'sans-serif': 'Global Sans Serif', monospace: 'Global Monospace' };
  return value.split(',').map(part => {
    const family = part.trim();
    const bundled = /^"([^"]+)"$/.exec(family);
    if (bundled) return `./fonts/#${bundled[1]}`;
    if (Object.hasOwn(systemFamilies, family)) return systemFamilies[family];
    throw new Error(`Unsupported installer font family: ${family}`);
  }).join(', ');
}

export function wpfColor(value) {
  if (/^#[\da-f]{6}$/i.test(value)) return value;
  const rgba = value?.match(/^rgba\((\d+),\s*(\d+),\s*(\d+),\s*([\d.]+)\)$/);
  if (rgba) return '#' + [Math.round(Number(rgba[4]) * 255), ...rgba.slice(1, 4).map(Number)]
    .map(number => number.toString(16).padStart(2, '0')).join('');
  const hsl = value?.match(/^hsl\(0\s+0%\s+(\d+)%\)$/);
  const cool = value?.match(/^hsl\(240\s+16%\s+(\d+)%\)$/);
  if (hsl || cool) {
    const light = Number((hsl ?? cool)[1]) / 100;
    const chroma = cool ? (1 - Math.abs(2 * light - 1)) * 0.16 : 0;
    const base = light - chroma / 2;
    return '#' + [base, base, base + chroma].map(n => Math.round(n * 255).toString(16).padStart(2, '0')).join('');
  }
  throw new Error(`Unsupported installer token color: ${value}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const arguments_ = process.argv.slice(2);
  if (arguments_.length !== 4 || arguments_.some(value => !value))
    throw new Error('Usage: prepare-installer.mjs <engine> <embedded-application-payload> <build-directory> <pawnio-setup>');
  const [engine, applicationPayload, directory, pawnIoSetup] = arguments_;
  console.log(JSON.stringify(prepareInstaller(engine, applicationPayload, directory, pawnIoSetup)));
}
