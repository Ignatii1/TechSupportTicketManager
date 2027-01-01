# Образцы таблиц для tests/tables.rs: всё придумано. Пишут их настоящие программы — xlsxwriter, openpyxl, xlwt и LibreOffice.
import sys; sys.path.insert(0, "../pylibs")
import datetime as d, xlsxwriter, openpyxl, xlwt
# 1. xlsxwriter: общие строки, жирные куски, форматы, формулы с итогом
wb = xlsxwriter.Workbook("orders.xlsx"); ws = wb.add_worksheet("Заказы & возвраты"); w2 = wb.add_worksheet("Коды"); wb.add_worksheet("Пустой")
bold = wb.add_format({"bold": True}); day = wb.add_format({"num_format": "dd.mm.yyyy"}); at = wb.add_format({"num_format": "dd.mm.yyyy hh:mm"}); clock = wb.add_format({"num_format": "h:mm"})
pad = wb.add_format({"num_format": "000000000"}); money = wb.add_format({"num_format": '# ##0.00 "руб. за день"'})
for i, t in enumerate(["Документ", "Дата", "Принято", "Время", "Сумма", "Верно", "Итог"]): ws.write(0, i, t, bold)
ws.write_number(1, 0, 12345, pad); ws.write_datetime(1, 1, d.datetime(2026, 11, 5), day); ws.write_datetime(1, 2, d.datetime(2026, 11, 5, 14, 30), at); ws.write_datetime(1, 3, d.time(9, 5), clock)
ws.write_number(1, 4, 1234.5, money); ws.write_boolean(1, 5, True); ws.write_formula(1, 6, "=E2*2", None, 2469)
ws.write_rich_string(3, 0, "наряд ", bold, "№ 7", " — <срочно> & «сейчас»"); ws.write_formula(3, 1, '=A1&"!"', None, "Документ!"); ws.write_boolean(3, 5, False); ws.write_formula(3, 6, "=1/0", None, "#DIV/0!")
ws.write_string(4, 0, "две\nстроки"); ws.write_number(4, 1, 0.1); ws.write_number(4, 2, -3); ws.write_number(4, 3, 460123456789012345)
w2.write_string(0, 0, "0104600000000008215abcdefghijklmnopqrs\x1d91EE06\x1d92dGVzdA==")
wb.close()
# 2. openpyxl потоком: строки внутри ячеек, 1904
wb = openpyxl.Workbook(write_only=True); wb.epoch = openpyxl.utils.datetime.CALENDAR_MAC_1904; ws = wb.create_sheet("Лист"); ws.append(["Имя", "Число"]); ws.append(["один", 1]); ws.append([None, None]); ws.append([d.datetime(2026, 3, 1), 2.5])
wb.save("plain.xlsx")
# тот же файл в архиве, где размеры и места — в полях zip64
import zipfile; zipfile.ZIP64_LIMIT = 10
with zipfile.ZipFile("plain.xlsx") as old, zipfile.ZipFile("zip64.xlsx", "w", zipfile.ZIP_DEFLATED) as new:
    for name in old.namelist(): new.writestr(name, old.read(name))
zipfile.ZIP64_LIMIT = (1 << 31) - 1
# формулы без итога: LibreOffice считает их сам, когда пересохраняет в .xls
wb = openpyxl.Workbook(); ws = wb.active; ws.append([21, '="итог "&A1', "=A1*2", "=A1=21", "=A1=22", '=""']); wb.save("formulas.xlsx")
# 3. xlwt: общие строки длиннее записи, рвутся посреди слова
wb = xlwt.Workbook(encoding="utf-8"); ws = wb.add_sheet("Длинный")
for i in range(400): ws.write(i, 0, f"строка {i} " + "абвгд" * (i % 23) + " конец"); ws.write(i, 1, "latin %d " % i + "xyz" * (i % 31)); ws.write(i, 2, i / 4)
wb.save("long.xls")
# 4. soffice --headless --convert-to xls:"MS Excel 97" orders.xlsx formulas.xlsx
