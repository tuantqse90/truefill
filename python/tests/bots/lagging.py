from truefill import Bot, ichimoku, vwap_from


class Lagging(Bot):
    """Counts the lines Ichimoku hands a bot, then asks for the anchored VWAP."""

    def on_bar(self, bar):
        lines = len(ichimoku(9, 26, 52).lines)
        if lines != 2:
            raise AssertionError(f"Ichimoku handed a bot {lines} lines")
        if bar.index == 400:
            vwap_from(140)
