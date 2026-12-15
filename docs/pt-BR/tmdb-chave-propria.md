# Use sua própria chave do TMDb

O app pode consultar o TMDb para mostrar descrições, elenco, fotos e notas de filmes e séries. Isso ajuda a identificar os títulos e a completar as informações do catálogo.

Por padrão, quando a versão instalada foi preparada com um servidor do projeto que oferece esse recurso, o app o usa automaticamente. Nesse caso, você não precisa criar conta nem informar uma chave. Se o build não incluir esse servidor, ou se preferir usar sua própria chave, siga os passos abaixo. O uso de uma chave própria é opcional.

## Criar uma chave

1. Crie uma conta gratuita no TMDb.
2. Na área de configurações da conta, solicite uma chave de API. Escolha o uso não comercial e informe os dados solicitados pelo TMDb.
3. Se houver opção, prefira o **Token de leitura da API** (API Read Access Token, versão 4). Trate a chave como uma senha: não a publique nem a envie a outras pessoas.

## Informar a chave na TV

1. Abra **Configurações**.
2. Selecione **TMDb (opcional)**.
3. Selecione **Chave do TMDb (opcional)** e digite sua chave usando o teclado da TV.
4. Salve. Se a opção estiver disponível, use **Testar chave** para conferir.

A tela não mostra a chave depois de salva. Ela fica guardada somente neste aparelho. O app usa a chave para consultar o TMDb; sem ela, o app continua funcionando, mas esse recurso pode não estar disponível.

## Android TV

1. Abra **Configurações** no app.
2. Toque em **TMDb (opcional)**.
3. Escolha **Chave do TMDb (opcional)**, informe sua chave e salve.
4. Selecione **Testar chave**, se aparecer, para conferir.

No Android TV, a chave fica guardada no armazenamento seguro do aparelho. Ela não é incluída em exportações do app.

## Trocar ou remover

Para trocar a chave, volte a **Configurações > TMDb (opcional) > Chave do TMDb** e informe a nova. Para removê-la, abra a mesma tela e escolha **Remover a chave do TMDb**. Sem uma chave própria, o app volta ao comportamento disponível para aquele build, que pode incluir o servidor do projeto.

O app usa a API do TMDb, mas não é endossado nem certificado pelo TMDb.
