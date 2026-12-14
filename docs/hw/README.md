# The hardware

A page for each part of the Game Boy and the Game Boy Color, and for its games' files. Each one says
what the part does, how gbemu emulates it, where its facts are from, and what is missing.
[Architecture](../architecture.md) says how the parts run together.

- [The processor](cpu.md): the SM83, its timing, interrupts, HALT and STOP
- [Memory](memory.md): the memory map, the I/O registers, OAM DMA and HDMA
- [The picture](ppu.md): modes, the pixel FIFOs, objects, palettes and colour correction
- [Sound](apu.md): the four channels, the frame sequencer and the output
- [Timer, serial port and infrared](timer-and-serial.md)
- [The buttons](joypad.md)
- [Cartridges and game files](cartridges.md): the header, the mappers, clocks, saves, rumble and the
  Pocket Camera
- [The boot programs](boot.md): ours, in place of the console's boot ROMs

The models are SameBoy's: the Game Boy (DMG, CPU revision B), the Game Boy Pocket and Light (MGB),
the Game Boy Color (CPU revisions 0 and A to E), and the Game Boy Advance and Game Boy Player
running a Game Boy game. They differ in timing, in what RAM holds at power on, and in their
glitches. The app offers `Auto`, Game Boy (DMG-B), Game Boy Color (CGB-E), Game Boy Pocket (MGB),
Game Boy Advance (AGB-A), and Game Boy Player (GBP-A).
