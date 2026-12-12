from truefill import Bot, zigzag


class Peeks(Bot):
    def on_bar(self, bar):
        if zigzag(4).last > bar.close:
            self.buy(self.cash)
