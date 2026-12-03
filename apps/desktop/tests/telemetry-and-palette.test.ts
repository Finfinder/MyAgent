import { describe, expect, it } from 'vitest';
import { AppSettingsSchema, HardwareTelemetrySchema } from '@myagent/shared';
import { Boxes, Moon } from 'lucide-react';
import {
  filterCommandItems,
  type CommandPaletteItem,
} from '../src/components/layout/CommandPalette';
import { clampPercent, formatGb } from '../src/components/layout/TelemetryFooter';

describe('telemetry helpers & schemas', () => {
  it('formats MB to GB and clamps percentages safely', () => {
    expect(formatGb(16384)).toBe('16.0');
    expect(formatGb(12288)).toBe('12.0');
    expect(clampPercent(8192, 16384)).toBe(50);
    expect(clampPercent(20000, 16384)).toBe(100);
    expect(clampPercent(100, 0)).toBe(0);
    expect(clampPercent(-50, 100)).toBe(0);
  });

  it('validates HardwareTelemetry with CPU and GPU temperatures', () => {
    const parsed = HardwareTelemetrySchema.parse({
      cpuUsagePercent: 24.5,
      cpuTemperatureCelsius: 57.0,
      cpuTemperatureSource: 'acpi-thermal-zone',
      ramUsedMb: 12000,
      ramTotalMb: 32768,
      gpus: [
        {
          name: 'NVIDIA GeForce RTX 4090',
          utilizationPercent: 18,
          vramUsedMb: 4096,
          vramTotalMb: 24576,
          temperatureCelsius: 49,
          source: 'nvidia-smi',
        },
      ],
      sampledAtEpochMs: Date.now(),
    });
    expect(parsed.cpuTemperatureCelsius).toBe(57);
    expect(parsed.gpus[0]?.temperatureCelsius).toBe(49);
  });

  it('validates AppSettings schema', () => {
    const parsed = AppSettingsSchema.parse({
      theme: 'light',
      computeBackend: 'vulkan',
      vramLimitGb: 16,
    });
    expect(parsed.theme).toBe('light');
    expect(parsed.computeBackend).toBe('vulkan');
  });
});

describe('command palette filtering', () => {
  const sampleItems: CommandPaletteItem[] = [
    {
      id: 'nav:models',
      label: 'Modele',
      keywords: 'models',
      group: 'navigation',
      icon: Boxes,
      onSelect: () => {},
    },
    {
      id: 'action:toggle-theme',
      label: 'Przełącz na ciemny motyw',
      keywords: 'theme dark light motyw',
      group: 'actions',
      icon: Moon,
      onSelect: () => {},
    },
  ];

  it('returns all items on empty query and filters by label or keywords', () => {
    expect(filterCommandItems(sampleItems, '')).toHaveLength(2);
    expect(filterCommandItems(sampleItems, 'model').map((i) => i.id)).toEqual(['nav:models']);
    expect(filterCommandItems(sampleItems, 'DARK').map((i) => i.id)).toEqual([
      'action:toggle-theme',
    ]);
    expect(filterCommandItems(sampleItems, 'nonexistent')).toEqual([]);
  });
});
