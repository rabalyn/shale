from datetime import date, timedelta

LAST_FROST = date(2026, 5, 15)

def sow_date(weeks_before: int) -> date:
    """Day to start a seed indoors."""
    return LAST_FROST - timedelta(weeks=weeks_before)

for name, weeks in {"tomatoes": 8, "pumpkins": 3}.items():
    print(name, sow_date(weeks))
