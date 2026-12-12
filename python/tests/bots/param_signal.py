from truefill import Bot, Param


class Clash(Bot):
    signal = Param(9, 3, 20)

    def on_bar(self, bar):
        pass
