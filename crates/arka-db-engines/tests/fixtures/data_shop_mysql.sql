-- Fixture anonimizado para las pruebas live de datos (F-08).
-- Se recrea en cada ejecución; no depende de datos reales de producción.
DROP TABLE IF EXISTS arka_data_fixture;
CREATE TABLE arka_data_fixture (
    id INT PRIMARY KEY,
    name VARCHAR(100) NOT NULL,
    total DECIMAL(10,2)
);
INSERT INTO arka_data_fixture (id, name, total) VALUES
    (1, 'Ana', 12.50),
    (2, 'Luis', 20.00);
