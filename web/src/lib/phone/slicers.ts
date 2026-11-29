// What each slicer calls the parts of adding POP as a physical printer
// (#42), as OrcaSlicer 2.3 and PrusaSlicer 2.9 label them.

export type Slicer = {
  id: 'orca' | 'prusa';
  name: string;
  /** How to open its physical-printer settings. */
  open: string;
  hostTypeField: string;
  /** The host type that speaks OctoPrint, which POP answers as. */
  hostType: string;
  addressField: string;
  keyField: string;
  /** How to send a print, once it is added. */
  send: string;
  note: string;
};

export const SLICERS: readonly Slicer[] = [
  {
    id: 'orca',
    name: 'OrcaSlicer',
    open: 'In OrcaSlicer, on the Prepare tab, choose the printer you print on, then click the connection button (the Wi-Fi symbol) beside its name.',
    hostTypeField: 'Host Type',
    hostType: 'Octo/Klipper',
    addressField: 'Hostname, IP or URL',
    keyField: 'API Key / Password',
    send: 'To send a print, slice it, then open the menu beside Print plate and choose Send. Upload and print works too.',
    note: 'A Bambu printer’s preset has no such button: export the plate as a .gcode.3mf instead, and send it from Prints, here.',
  },
  {
    id: 'prusa',
    name: 'PrusaSlicer',
    open: 'In PrusaSlicer, on the Plater, choose the printer you print on, then click the cog beside its name: Add physical printer. Give it a name, such as “POP”.',
    hostTypeField: 'Host Type',
    hostType: 'OctoPrint',
    addressField: 'Hostname, IP or URL',
    keyField: 'API Key / Password',
    send: 'To send a print, slice it, then click Send to printer and Upload. Upload and print works too.',
    note: 'SuperSlicer is set up the same way.',
  },
];
