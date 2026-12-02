// What each slicer calls the parts of adding POP as a physical printer
// (#42), as OrcaSlicer 2.5.0 and PrusaSlicer 2.9.4 label them: read off
// the slicers themselves, set up against a running POP on a test machine,
// where each pressed Test, was told it connected, and uploaded a print
// POP kept. The screenshots in public/help/slicers are from that run,
// with the key blacked out.

/** A screenshot of a step. */
export type Shot = {
  src: string;
  /** What it shows, for a screen reader. */
  alt: string;
  width: number;
  height: number;
};

export type Slicer = {
  id: 'orca' | 'prusa';
  name: string;
  /** How to open its physical-printer settings. */
  open: string;
  hostTypeField: string;
  /** The host type that speaks OctoPrint, which POP answers as. */
  hostType: string;
  /** What the host type starts as, when it isn't that already. */
  hostTypeStarts?: string;
  addressField: string;
  keyField: string;
  /** How to send a print, once it is added. */
  send: string;
  note: string;
  /** Screenshots, by the step they show. */
  shots: { open: Shot[]; fields: Shot[]; test: Shot[]; send: Shot[] };
};

const shot = (file: string, alt: string, width: number, height: number): Shot => ({
  src: `/help/slicers/${file}.png`,
  alt,
  width,
  height,
});

export const SLICERS: readonly Slicer[] = [
  {
    id: 'orca',
    name: 'OrcaSlicer',
    open: 'In OrcaSlicer, on the Prepare tab, choose the printer you print on, then click Connection: the Wi-Fi symbol beside Printer.',
    hostTypeField: 'Host Type',
    hostType: 'Octo/Klipper',
    addressField: 'Hostname, IP or URL',
    keyField: 'API Key / Password',
    send: 'To send a print, slice it with Slice plate, then click Print and Upload. If the button says Export G-code file, choose Print from the menu beside it first. Upload and Print works too.',
    note: 'A Bambu printer’s preset has no Connection button: export the plate as a .gcode.3mf instead, and send it from Prints, here.',
    shots: {
      open: [shot('orcaslicer-1-connection', 'OrcaSlicer’s Printer panel, with the Connection button, a Wi-Fi symbol, beside Printer.', 432, 120)],
      fields: [
        shot(
          'orcaslicer-2-octo-klipper-address-key',
          'OrcaSlicer’s Physical Printer window: Host Type Octo/Klipper, POP’s address under Hostname, IP or URL, and the key under API Key / Password.',
          636,
          402,
        ),
      ],
      test: [shot('orcaslicer-3-test', 'OrcaSlicer saying: Connection to OctoPrint is working correctly.', 636, 402)],
      send: [
        shot('orcaslicer-4-print', 'The Print button beside Slice plate, its menu open: Print, and Export G-code file.', 300, 100),
        shot('orcaslicer-5-upload', 'OrcaSlicer’s Send G-code to printer host window, with Upload, Upload and Print, and Cancel.', 518, 200),
      ],
    },
  },
  {
    id: 'prusa',
    name: 'PrusaSlicer',
    open: 'In PrusaSlicer, on the Plater, choose the printer you print on, click the cog beside it, then Add physical printer. Give it a name, such as “POP”.',
    hostTypeField: 'Host Type',
    hostType: 'OctoPrint',
    hostTypeStarts: 'PrusaLink',
    addressField: 'Hostname, IP or URL',
    keyField: 'API Key / Password',
    send: 'To send a print, slice it, then click the button with a G and an arrow, beside Export G-code, and Upload. Upload and Print works too.',
    note: 'SuperSlicer is set up the same way.',
    shots: {
      open: [shot('prusaslicer-1-add-physical-printer', 'PrusaSlicer’s printer cog, its menu open at Add physical printer.', 470, 230)],
      fields: [
        shot(
          'prusaslicer-2-octoprint-address-key',
          'PrusaSlicer’s Physical Printer window: named POP, Host Type OctoPrint, POP’s address under Hostname, IP or URL, and the key under API Key / Password.',
          800,
          535,
        ),
      ],
      test: [shot('prusaslicer-3-test', 'PrusaSlicer saying: Connection to OctoPrint works correctly.', 800, 535)],
      send: [
        shot('prusaslicer-4-send-button', 'Export G-code, and beside it the button with a G and an arrow that sends to the printer.', 470, 60),
        shot('prusaslicer-5-upload', 'PrusaSlicer’s Send G-Code to printer host window, with Upload, Upload and Print, and Cancel.', 518, 254),
      ],
    },
  },
];
